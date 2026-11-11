//! Shared setup for the end to end tests: a real git repo and fake tools.

// Every test binary compiles this but none of them use all of it.
#![allow(dead_code)]

use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use flakelight_rust_bench::{
    config::Config,
    error::Error,
    record::{self, RunOptions},
    tools::Tools,
    workspace::Workspace,
};

/// A captured cargo-criterion run, see `tests/fixtures`.
pub const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/criterion-libonly.jsonl"
);

/// `secs` after the unix epoch.
pub fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

/// 2001-09-09T01:46:40Z
pub fn now() -> SystemTime {
    at(1_000_000_000)
}

/// One `benchmark-complete` line with a symmetric confidence interval.
pub fn criterion_line(id: &str, typical: f64, half_width: f64) -> String {
    let stat = format!(
        r#"{{"estimate":{typical},"lower_bound":{},"upper_bound":{},"unit":"ns"}}"#,
        typical - half_width,
        typical + half_width
    );
    format!(
        r#"{{"reason":"benchmark-complete","id":"{id}","typical":{stat},"mean":{stat},"median":{stat},"median_abs_dev":{stat}}}"#
    )
}

pub struct Env {
    /// Holds the repo, the fake tools and, for some tests, other directories.
    pub dir: tempfile::TempDir,
    /// Directory inside the repo that is the cargo workspace, if not the root.
    sub: Option<&'static str>,
}

impl Env {
    /// A git repo with one commit in `repo/` and fake tools in `bin/`.
    /// `cargo_body` is the shell body of the fake `cargo`.
    pub fn new(cargo_body: &str) -> Self {
        Self::build(|_| cargo_body.to_owned(), None)
    }

    /// Like [`Env::new`] but the fake cargo is built from the path of the temp
    /// dir everything lives in, so it can log somewhere inside it.
    pub fn new_with(cargo_body: impl FnOnce(&Path) -> String) -> Self {
        Self::build(cargo_body, None)
    }

    /// Like [`Env::new_with`] but the cargo workspace is the `sub` directory of
    /// the repo, which is where `tracked` lives too.
    pub fn in_subdir(cargo_body: impl FnOnce(&Path) -> String, sub: &'static str) -> Self {
        Self::build(cargo_body, Some(sub))
    }

    fn build(cargo_body: impl FnOnce(&Path) -> String, sub: Option<&'static str>) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let cargo_body = cargo_body(dir.path());
        let env = Self { dir, sub };
        fs::create_dir_all(env.workspace_dir()).expect("mkdir repo");
        fs::create_dir_all(env.bin()).expect("mkdir bin");
        fs::write(env.workspace_dir().join("tracked"), "one\n").expect("write");
        env.git(&["init", "-q"]);
        env.git(&["add", "."]);
        env.git(&["commit", "-q", "-m", "one"]);
        env.script("cargo", &cargo_body);
        env.script("rustc", "printf 'rustc 0.0.0-test\\n'");
        env
    }

    pub fn repo(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    /// The cargo workspace directory.
    pub fn workspace_dir(&self) -> PathBuf {
        self.sub
            .map_or_else(|| self.repo(), |sub| self.repo().join(sub))
    }

    pub fn bin(&self) -> PathBuf {
        self.dir.path().join("bin")
    }

    /// Writes `body` as an executable `sh` script in `bin/`.
    ///
    /// Running a file that was just written can fail with "text file busy"
    /// when tests run as threads of one process: another thread forks while
    /// our write handle is open, and until that child execs it holds a copy of
    /// the handle. Once any exec of the file succeeds no copy is left, so run
    /// it once here, retrying while it is busy. The script exits right away
    /// when `FAKE_WARM` is set.
    pub fn script(&self, name: &str, body: &str) {
        let path = self.bin().join(name);
        fs::write(
            &path,
            format!("#!/bin/sh\n[ -n \"$FAKE_WARM\" ] && exit 0\n{body}\n"),
        )
        .expect("write script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");

        for _ in 0..400 {
            match Command::new(&path).env("FAKE_WARM", "1").status() {
                Err(err) if err.kind() == ErrorKind::ExecutableFileBusy => {
                    thread::sleep(Duration::from_millis(5));
                }
                Ok(_) | Err(_) => return,
            }
        }
        panic!("{} stayed busy for 2 seconds", path.display());
    }

    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(self.repo())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Changes the tracked file to `content` and commits it.
    pub fn commit_tracked(&self, content: &str) {
        fs::write(self.workspace_dir().join("tracked"), content).expect("write");
        self.git(&["commit", "-q", "-a", "-m", content]);
    }

    pub fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    /// How many worktrees git has registered, the main checkout included.
    pub fn registered_worktrees(&self) -> usize {
        self.git(&["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count()
    }

    pub fn tools(&self) -> Tools {
        Tools {
            cargo: self.bin().join("cargo").into_os_string(),
            rustc: self.bin().join("rustc").into_os_string(),
            ..Tools::default()
        }
    }

    pub fn workspace(&self) -> Workspace {
        Workspace::at(self.workspace_dir().canonicalize().expect("canonical"))
    }

    pub fn run(&self, cfg: &Config, opts: &RunOptions) -> Result<Option<record::Recorded>, Error> {
        record::run(cfg, &self.workspace(), &self.tools(), opts, now())
    }
}

pub fn config(results_dir: impl Into<PathBuf>) -> Config {
    Config {
        name: "demo".into(),
        cargo_args: "-p demo".into(),
        regression_threshold: 5.0,
        results_dir: results_dir.into(),
    }
}

pub fn opts() -> RunOptions {
    RunOptions {
        machine_id: Some("testbox".into()),
        ..RunOptions::default()
    }
}

/// Shell body of a fake `cargo` that plays back the captured criterion run.
pub fn playback() -> String {
    format!("cat '{FIXTURE}'")
}

/// Sorted names of the entries in `dir`, empty if it doesn't exist.
pub fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}
