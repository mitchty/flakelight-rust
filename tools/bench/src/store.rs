//! The directory recorded runs live in and finding runs in it.
//!
//! Files are named `<utc time>-<short rev>[-dirty].json` so sorting by name is
//! chronological.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    config::Config, error::Error, git, schema::ResultsFile, tools::Tools, workspace::Workspace,
};

/// The results of one benchmark on one machine: `results_dir/NAME/MACHINE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultsDir {
    dir: PathBuf,
}

impl ResultsDir {
    /// Where runs of `cfg` on the machine `machine_id` are recorded.
    #[must_use]
    pub fn new(ws: &Workspace, cfg: &Config, machine_id: &str) -> Self {
        Self {
            dir: ws
                .resolve(&cfg.results_dir)
                .join(&cfg.name)
                .join(machine_id),
        }
    }

    /// The directory itself, it may not exist yet.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// Every recorded run, oldest first. A missing directory has no runs.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the directory exists but can't be read.
    pub fn list(&self) -> Result<Vec<PathBuf>, Error> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(Error::Io {
                    path: self.dir.clone(),
                    source,
                });
            }
        };

        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json") && path.is_file())
            .collect();
        files.sort();
        Ok(files)
    }

    /// Finds the run `selector` names, `None` if there isn't one.
    ///
    /// - `latest`: the newest run.
    /// - `previous`: the one before the newest.
    /// - the path of an existing file.
    /// - anything else is a git revision, resolved to the newest *clean* run
    ///   recorded at exactly that commit.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchResults`] for a `.json` path that doesn't exist,
    /// [`Error::NotResultsOrRev`] for something that is neither a file nor a
    /// revision, otherwise what listing and reading the runs fail with.
    pub fn resolve(
        &self,
        tools: &Tools,
        ws: &Workspace,
        selector: &str,
    ) -> Result<Option<PathBuf>, Error> {
        match selector {
            "latest" => Ok(self.list()?.pop()),
            "previous" => {
                let mut runs = self.list()?;
                runs.pop();
                Ok(runs.pop())
            }
            _ if Path::new(selector).is_file() => Ok(Some(PathBuf::from(selector))),
            _ if selector.ends_with(".json") => Err(Error::NoSuchResults(PathBuf::from(selector))),
            rev => self.at_rev(tools, ws, rev).map_err(|err| match err {
                Error::NotAGitRev(rev) => Error::NotResultsOrRev(rev),
                other => other,
            }),
        }
    }

    /// The newest run recorded at exactly the commit `rev` names, with a clean
    /// tree. Dirty runs never count, they can't be reproduced.
    ///
    /// # Errors
    ///
    /// [`Error::NotAGitRev`] if `rev` isn't a commit, otherwise what listing
    /// and reading the runs fail with.
    pub fn at_rev(
        &self,
        tools: &Tools,
        ws: &Workspace,
        rev: &str,
    ) -> Result<Option<PathBuf>, Error> {
        let sha = git::resolve_commit(tools, &ws.root, rev)?
            .ok_or_else(|| Error::NotAGitRev(rev.to_owned()))?;
        let short: String = sha.chars().take(10).collect();
        // The short rev in the name narrows it down, the file has the last word.
        for path in self.list()?.into_iter().rev() {
            let named_for_it = path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains(&format!("-{short}")));
            if !named_for_it {
                continue;
            }
            let file = ResultsFile::read(&path)?;
            if file.git.rev == sha && !file.git.dirty {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::schema::{GitInfo, Machine};

    fn cfg() -> Config {
        Config {
            name: "demo".into(),
            cargo_args: String::new(),
            regression_threshold: 5.0,
            results_dir: "bench-results".into(),
        }
    }

    fn run_file(stamp: &str, rev: &str, dirty: bool) -> ResultsFile {
        ResultsFile {
            schema: 1,
            name: "demo".into(),
            recorded_at: stamp.into(),
            cargo_args: String::new(),
            git: GitInfo {
                rev: rev.into(),
                dirty,
            },
            machine: Machine {
                id: "m".into(),
                os: "Linux".into(),
                kernel: "6".into(),
                arch: "x86_64".into(),
                cpu: "unknown".into(),
                cpus: None,
                mem_bytes: None,
                rustc: "rustc".into(),
            },
            benchmarks: Default::default(),
        }
    }

    /// Writes a run into `store` under its canonical file name.
    fn record(store: &ResultsDir, stamp: &str, rev: &str, dirty: bool) -> PathBuf {
        let file = run_file(stamp, rev, dirty);
        let path = store.path().join(file.file_name());
        file.write(&path).expect("write");
        path
    }

    fn setup() -> (tempfile::TempDir, Workspace, ResultsDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let ws = Workspace::at(dir.path());
        let store = ResultsDir::new(&ws, &cfg(), "m");
        (dir, ws, store)
    }

    #[test]
    fn lives_under_name_and_machine() {
        let ws = Workspace::at("/w");
        assert_eq!(
            ResultsDir::new(&ws, &cfg(), "box").path(),
            Path::new("/w/bench-results/demo/box")
        );
        let mut absolute = cfg();
        absolute.results_dir = "/elsewhere".into();
        assert_eq!(
            ResultsDir::new(&ws, &absolute, "box").path(),
            Path::new("/elsewhere/demo/box")
        );
    }

    #[test]
    fn a_missing_directory_has_no_runs() {
        let (_dir, ws, store) = setup();
        assert_eq!(store.list().expect("list"), Vec::<PathBuf>::new());
        let tools = Tools::default();
        assert_eq!(store.resolve(&tools, &ws, "latest").expect("ok"), None);
        assert_eq!(store.resolve(&tools, &ws, "previous").expect("ok"), None);
    }

    #[test]
    fn list_is_chronological_and_json_only() {
        let (_dir, _ws, store) = setup();
        let late = record(&store, "20261111T000000Z", &"b".repeat(40), false);
        let early = record(&store, "20261110T000000Z", &"a".repeat(40), false);
        fs::write(store.path().join("notes.txt"), "x").expect("write");
        fs::create_dir(store.path().join("dir.json")).expect("mkdir");
        assert_eq!(store.list().expect("list"), [early, late]);
    }

    #[test]
    fn latest_and_previous() {
        let (_dir, ws, store) = setup();
        let tools = Tools::default();
        let first = record(&store, "20261110T000000Z", &"a".repeat(40), false);
        assert_eq!(
            store.resolve(&tools, &ws, "previous").expect("ok"),
            None,
            "one run has no previous"
        );
        let second = record(&store, "20261111T000000Z", &"b".repeat(40), false);
        assert_eq!(
            store.resolve(&tools, &ws, "latest").expect("ok"),
            Some(second)
        );
        assert_eq!(
            store.resolve(&tools, &ws, "previous").expect("ok"),
            Some(first)
        );
    }

    #[test]
    fn existing_files_resolve_to_themselves_and_missing_json_is_an_error() {
        let (dir, ws, store) = setup();
        let tools = Tools::default();
        let file = dir.path().join("custom.json");
        fs::write(&file, "{}").expect("write");
        let selector = file.to_string_lossy().into_owned();
        assert_eq!(
            store.resolve(&tools, &ws, &selector).expect("ok"),
            Some(file)
        );

        let missing = dir
            .path()
            .join("missing.json")
            .to_string_lossy()
            .into_owned();
        assert!(matches!(
            store.resolve(&tools, &ws, &missing),
            Err(Error::NoSuchResults(_))
        ));
    }

    /// A repo with two commits, returns their hashes oldest first.
    fn repo_with_two_commits() -> (tempfile::TempDir, String, String) {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(dir.path())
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
        };
        git(&["init", "-q"]);
        fs::write(dir.path().join("f"), "1").expect("write");
        git(&["add", "f"]);
        git(&["commit", "-q", "-m", "one"]);
        let first = git(&["rev-parse", "HEAD"]);
        fs::write(dir.path().join("f"), "2").expect("write");
        git(&["commit", "-q", "-a", "-m", "two"]);
        let second = git(&["rev-parse", "HEAD"]);
        (dir, first, second)
    }

    #[test]
    fn revs_resolve_to_the_newest_clean_run_at_that_commit() {
        let (repo, first, second) = repo_with_two_commits();
        let ws = Workspace::at(repo.path().canonicalize().expect("canonical"));
        let store = ResultsDir::new(&ws, &cfg(), "m");
        let tools = Tools::default();

        record(&store, "20261110T000000Z", &first, false);
        let old_clean_newer = record(&store, "20261110T120000Z", &first, false);
        record(&store, "20261110T130000Z", &first, true);
        let other = record(&store, "20261111T000000Z", &second, false);

        assert_eq!(
            store.resolve(&tools, &ws, "HEAD~1").expect("ok"),
            Some(old_clean_newer),
            "dirty runs never match a rev, newest clean one wins"
        );
        assert_eq!(store.resolve(&tools, &ws, "HEAD").expect("ok"), Some(other));
    }

    #[test]
    fn a_rev_with_no_recorded_run_is_none() {
        let (repo, first, _second) = repo_with_two_commits();
        let ws = Workspace::at(repo.path().canonicalize().expect("canonical"));
        let store = ResultsDir::new(&ws, &cfg(), "m");
        record(&store, "20261110T000000Z", &first, true);
        assert_eq!(
            store.resolve(&Tools::default(), &ws, "HEAD~1").expect("ok"),
            None
        );
    }

    #[test]
    fn something_that_is_not_a_file_or_rev_is_an_error() {
        let (repo, _first, _second) = repo_with_two_commits();
        let ws = Workspace::at(repo.path().canonicalize().expect("canonical"));
        let store = ResultsDir::new(&ws, &cfg(), "m");
        assert!(matches!(
            store.resolve(&Tools::default(), &ws, "no-such-thing"),
            Err(Error::NotResultsOrRev(_))
        ));
    }
}
