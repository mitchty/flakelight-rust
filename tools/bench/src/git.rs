//! Asking git what is being benchmarked.

use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{cmd, error::Error, schema::GitInfo, tools::Tools};

/// The full commit hash `rev` names in the repository containing `dir`, or
/// `None` if there is no such commit.
///
/// # Errors
///
/// [`Error::Spawn`] if git can't be run at all.
pub fn resolve_commit(tools: &Tools, dir: &Path, rev: &str) -> Result<Option<String>, Error> {
    let spec = format!("{rev}^{{commit}}");
    match cmd::capture(
        &tools.git,
        &["rev-parse", "--verify", "--quiet", &spec],
        Some(dir),
    ) {
        Ok(sha) => Ok(Some(sha)),
        Err(Error::CommandFailed { .. }) => Ok(None),
        Err(other) => Err(other),
    }
}

/// Absolute top level directory of the repository containing `dir`.
///
/// # Errors
///
/// If `dir` isn't in a repository, or the answer can't be resolved.
pub fn toplevel(tools: &Tools, dir: &Path) -> Result<PathBuf, Error> {
    let top = cmd::capture(&tools.git, &["rev-parse", "--show-toplevel"], Some(dir))?;
    let top = Path::new(&top);
    top.canonicalize().map_err(|source| Error::Io {
        path: top.to_owned(),
        source,
    })
}

/// A temporary detached checkout of a commit. Removed again when dropped, also
/// on error paths, so a failed benchmark doesn't leave worktrees registered in
/// the repo.
#[derive(Debug)]
pub struct Worktree {
    git: OsString,
    repo: PathBuf,
    path: PathBuf,
}

impl Worktree {
    /// Checks `sha` out into a fresh directory under the system temp dir.
    ///
    /// # Errors
    ///
    /// If git fails, e.g. `repo` isn't a repository or `sha` doesn't exist.
    pub fn add(tools: &Tools, repo: &Path, sha: &str) -> Result<Self, Error> {
        // Same commit twice, in one process or after a crashed run that
        // leaked its directory, must not share a path: pid for other
        // processes, a counter for threads, the clock for a recycled pid.
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let short: String = sha.chars().take(10).collect();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or_default();
        let path = std::env::temp_dir().join(format!(
            "flakelight-rust-bench-{}-{}-{nanos}-{short}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed),
        ));
        let args: [&OsStr; 6] = [
            "worktree".as_ref(),
            "add".as_ref(),
            "--quiet".as_ref(),
            "--detach".as_ref(),
            path.as_os_str(),
            sha.as_ref(),
        ];
        cmd::capture(&tools.git, &args, Some(repo))?;
        Ok(Self {
            git: tools.git.clone(),
            repo: repo.to_owned(),
            path,
        })
    }

    /// Root of the checkout.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        // Best effort, there is nowhere to report a failure from a destructor.
        let _ = Command::new(&self.git)
            .args(["worktree", "remove", "--force"])
            .arg(&self.path)
            .current_dir(&self.repo)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// The [`GitInfo`] of the checkout containing `dir`.
///
/// Recorded results usually live inside the checkout, so `ignore`, relative to
/// `dir`, is left out of the dirty check or every second run would be
/// `-dirty`.
///
/// # Errors
///
/// [`Error::Spawn`] if git isn't available, [`Error::CommandFailed`] if `dir`
/// isn't in a repository or has no commits.
pub fn info(tools: &Tools, dir: &Path, ignore: Option<&Path>) -> Result<GitInfo, Error> {
    let rev = cmd::capture(&tools.git, &["rev-parse", "HEAD"], Some(dir))?;

    let exclude = ignore.map(|path| format!(":(exclude){}", path.display()));
    let status_args: Vec<&str> = ["status", "--porcelain", "--", "."]
        .into_iter()
        .chain(exclude.as_deref())
        .collect();
    let dirty = !cmd::capture(&tools.git, &status_args, Some(dir))?.is_empty();

    Ok(GitInfo { rev, dirty })
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use super::*;

    /// A throwaway repo with one commit containing `tracked`.
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("tracked"), "one\n").expect("write");
        git(dir.path(), &["init", "-q"]);
        git(dir.path(), &["add", "tracked"]);
        git(dir.path(), &["commit", "-q", "-m", "one"]);
        dir
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn clean_checkout() {
        let dir = repo();
        let info = info(&Tools::default(), dir.path(), None).expect("info");
        assert_eq!(info.rev.len(), 40);
        assert!(!info.dirty);
    }

    #[test]
    fn modified_tracked_file_is_dirty() {
        let dir = repo();
        fs::write(dir.path().join("tracked"), "two\n").expect("write");
        assert!(
            info(&Tools::default(), dir.path(), None)
                .expect("info")
                .dirty
        );
    }

    #[test]
    fn untracked_files_count_unless_ignored() {
        let dir = repo();
        fs::create_dir(dir.path().join("bench-results")).expect("mkdir");
        fs::write(dir.path().join("bench-results/run.json"), "{}").expect("write");

        let tools = Tools::default();
        assert!(info(&tools, dir.path(), None).expect("info").dirty);
        let ignored = info(&tools, dir.path(), Some(Path::new("bench-results"))).expect("info");
        assert!(
            !ignored.dirty,
            "the results dir must not make the tree dirty"
        );

        fs::write(dir.path().join("other"), "x").expect("write");
        let other = info(&tools, dir.path(), Some(Path::new("bench-results"))).expect("info");
        assert!(other.dirty, "ignoring one dir must not hide everything");
    }

    #[test]
    fn not_a_repository_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(info(&Tools::default(), dir.path(), None).is_err());
    }

    #[test]
    fn revs_resolve_to_full_hashes() {
        let dir = repo();
        let tools = Tools::default();
        let head = info(&tools, dir.path(), None).expect("info").rev;
        assert_eq!(
            resolve_commit(&tools, dir.path(), "HEAD").expect("runs"),
            Some(head.clone())
        );
        assert_eq!(
            resolve_commit(&tools, dir.path(), &head[..8]).expect("runs"),
            Some(head)
        );
        assert_eq!(
            resolve_commit(&tools, dir.path(), "no-such-rev").expect("runs"),
            None
        );
    }

    #[test]
    fn toplevel_finds_the_repo_root_from_a_subdir() {
        let dir = repo();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).expect("mkdir");
        assert_eq!(
            toplevel(&Tools::default(), &sub).expect("toplevel"),
            dir.path().canonicalize().expect("canonical")
        );
    }

    fn registered_worktrees(dir: &Path) -> usize {
        let out = Command::new("git")
            .args(["worktree", "list", "--porcelain"])
            .current_dir(dir)
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.starts_with("worktree "))
            .count()
    }

    #[test]
    fn a_worktree_checks_out_the_commit_and_cleans_up_on_drop() {
        let dir = repo();
        let tools = Tools::default();
        let first = info(&tools, dir.path(), None).expect("info").rev;
        fs::write(dir.path().join("tracked"), "two\n").expect("write");
        git(dir.path(), &["commit", "-q", "-a", "-m", "two"]);

        let worktree = Worktree::add(&tools, dir.path(), &first).expect("add");
        let path = worktree.path().to_owned();
        assert_eq!(
            fs::read_to_string(path.join("tracked")).expect("checked out"),
            "one\n"
        );
        assert_eq!(registered_worktrees(dir.path()), 2);

        drop(worktree);
        assert!(!path.exists(), "directory removed");
        assert_eq!(registered_worktrees(dir.path()), 1, "registration removed");
    }

    #[test]
    fn the_same_commit_can_be_checked_out_twice_at_once() {
        let dir = repo();
        let tools = Tools::default();
        let sha = info(&tools, dir.path(), None).expect("info").rev;

        let first = Worktree::add(&tools, dir.path(), &sha).expect("first");
        let second = Worktree::add(&tools, dir.path(), &sha).expect("second");
        assert_ne!(first.path(), second.path());
        assert!(first.path().exists() && second.path().exists());
        assert_eq!(registered_worktrees(dir.path()), 3);

        drop((first, second));
        assert_eq!(registered_worktrees(dir.path()), 1);
    }

    #[test]
    fn a_worktree_of_an_unknown_commit_is_an_error_and_leaves_nothing() {
        let dir = repo();
        let bogus = "0123456789012345678901234567890123456789";
        assert!(Worktree::add(&Tools::default(), dir.path(), bogus).is_err());
        assert_eq!(registered_worktrees(dir.path()), 1);
    }
}
