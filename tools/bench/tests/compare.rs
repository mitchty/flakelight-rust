//! End to end tests of choosing and comparing runs, including benchmarking a
//! git revision in a throwaway worktree, against a real git repo and a fake
//! `cargo`.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::{Env, at, config, criterion_line, opts};
use flakelight_rust_bench::{
    compare::{Verdict, compare},
    error::Error,
    record,
    schema::ResultsFile,
    select::{Selection, select},
};

/// Where the fake cargo claims the shared target dir is.
const TARGET: &str = "/shared/target";

/// A fake `cargo` that answers `metadata`, and for `criterion` logs where it
/// ran and with which `CARGO_TARGET_DIR`, then reports 1000ns if `tracked` says
/// `one` and 1500ns otherwise. A `tracked` of `broken` makes it fail.
fn cargo(log: &Path) -> String {
    format!(
        r#"
case "$1" in
metadata) printf '{{"target_directory":"{TARGET}"}}\n' ;;
criterion)
  printf '%s %s\n' "$PWD" "${{CARGO_TARGET_DIR:-unset}}" >> '{log}'
  case "$(cat tracked)" in
  broken) exit 1 ;;
  one) printf '%s\n' '{fast}' ;;
  *) printf '%s\n' '{slow}' ;;
  esac ;;
esac
"#,
        log = log.display(),
        fast = criterion_line("add", 1000.0, 10.0),
        slow = criterion_line("add", 1500.0, 10.0),
    )
}

fn env_with_log() -> (Env, PathBuf) {
    let env = Env::new_with(|root| cargo(&root.join("cargo.log")));
    let log = env.dir.path().join("cargo.log");
    (env, log)
}

fn calls(log: &Path) -> Vec<(String, String)> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(cwd, target)| (cwd.to_owned(), target.to_owned()))
        .collect()
}

fn read(path: &Path) -> ResultsFile {
    ResultsFile::read(path).expect("results file")
}

/// Records the working tree as it is now, at `secs` after the epoch.
fn record_now(env: &Env, secs: u64) -> record::Recorded {
    record::record(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(secs),
    )
    .expect("recorded")
}

#[test]
fn a_rev_is_benchmarked_in_a_worktree_and_compared_against_head() {
    let (env, log) = env_with_log();
    let first = env.head();
    env.commit_tracked("two\n");
    let head_run = record_now(&env, 1_000_000_000);
    assert_eq!(head_run.file.git.rev, env.head());

    let picked = select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_100),
        Some("HEAD~1"),
        &[],
    )
    .expect("selected");

    // Base is the old commit, measured by the worktree, head is our run.
    let base = read(&picked.base);
    assert_eq!(base.git.rev, first);
    assert!(!base.git.dirty);
    assert_eq!(picked.head, head_run.path);

    let cmp = compare(&base, &read(&picked.head), 5.0);
    assert_eq!(cmp.regressions(), 1, "{cmp:?}");
    assert_eq!(cmp.rows[0].verdict, Verdict::Regressed);

    // The second call ran in a different directory with the shared target dir.
    let calls = calls(&log);
    assert_eq!(calls.len(), 2, "{calls:?}");
    let ambient = std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "unset".to_owned());
    assert_eq!(calls[0].1, ambient, "the normal run leaves cargo alone");
    let (worktree_cwd, target) = &calls[1];
    assert_eq!(target, TARGET);
    assert_ne!(Path::new(worktree_cwd), env.workspace().root);
    assert!(
        worktree_cwd.contains("flakelight-rust-bench-"),
        "{worktree_cwd}"
    );

    // And it is gone again.
    assert!(!Path::new(worktree_cwd).exists());
    assert_eq!(env.registered_worktrees(), 1);
}

#[test]
fn an_already_recorded_rev_is_not_benchmarked_again() {
    let (env, log) = env_with_log();
    env.commit_tracked("two\n");
    record_now(&env, 1_000_000_000);
    let select_old = || {
        select(
            &config("bench-results"),
            &env.workspace(),
            &env.tools(),
            &opts(),
            at(1_000_000_100),
            Some("HEAD~1"),
            &[],
        )
        .expect("selected")
    };

    let first = select_old();
    assert_eq!(calls(&log).len(), 2);
    let second = select_old();
    assert_eq!(calls(&log).len(), 2, "reused the recorded run");
    assert_eq!(first, second);
}

#[test]
fn the_worktree_run_happens_at_the_same_spot_as_the_workspace() {
    let env = Env::in_subdir(|root| cargo(&root.join("cargo.log")), "sub");
    let log = env.dir.path().join("cargo.log");
    env.commit_tracked("two\n");
    record_now(&env, 1_000_000_000);

    select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_100),
        Some("HEAD~1"),
        &[],
    )
    .expect("selected");

    let calls = calls(&log);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        calls[1].0.ends_with("/sub"),
        "ran in {} instead of the sub directory",
        calls[1].0
    );
    assert_eq!(env.registered_worktrees(), 1);
    // Results go to the real workspace, not into the worktree.
    assert!(
        env.workspace_dir()
            .join("bench-results/demo/testbox")
            .is_dir()
    );
}

#[test]
fn a_failing_worktree_run_records_nothing_and_cleans_up() {
    let (env, log) = env_with_log();
    // A commit in the middle that makes the fake cargo fail.
    env.commit_tracked("broken\n");
    let broken = env.head();
    env.commit_tracked("two\n");

    let err = select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_000),
        Some(&broken),
        &[],
    )
    .expect_err("the benchmark fails");
    assert!(matches!(err, Error::CommandFailed { .. }), "{err:?}");

    assert!(!env.workspace_dir().join("bench-results").exists());
    assert_eq!(env.registered_worktrees(), 1);
    let calls = calls(&log);
    assert_eq!(calls.len(), 1);
    assert!(!Path::new(&calls[0].0).exists(), "worktree dir removed");
}

#[test]
fn without_a_rev_it_is_previous_against_latest() {
    let (env, _log) = env_with_log();
    let older = record_now(&env, 1_000_000_000);
    env.commit_tracked("two\n");
    let newer = record_now(&env, 1_000_000_100);
    let middle = record_now(&env, 1_000_000_200);

    let pick = |runs: &[&str]| {
        select(
            &config("bench-results"),
            &env.workspace(),
            &env.tools(),
            &opts(),
            at(1_000_000_300),
            None,
            &runs.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>(),
        )
    };

    assert_eq!(
        pick(&[]).expect("default"),
        Selection {
            base: newer.path.clone(),
            head: middle.path.clone()
        }
    );
    // Explicit paths and keywords mix freely.
    assert_eq!(
        pick(&[older.path.to_str().expect("utf8"), "latest"]).expect("explicit"),
        Selection {
            base: older.path.clone(),
            head: middle.path.clone()
        }
    );
    assert_eq!(
        pick(&["latest", older.path.to_str().expect("utf8")]).expect("swapped"),
        Selection {
            base: middle.path.clone(),
            head: older.path
        }
    );
}

#[test]
fn a_clean_rev_can_be_named_directly_as_base() {
    let (env, _log) = env_with_log();
    let first = env.head();
    let first_run = record_now(&env, 1_000_000_000);
    env.commit_tracked("two\n");
    let head_run = record_now(&env, 1_000_000_100);

    let picked = select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_200),
        None,
        &[first, "latest".to_owned()],
    )
    .expect("selected");
    assert_eq!(picked.base, first_run.path);
    assert_eq!(picked.head, head_run.path);
}

#[test]
fn nothing_recorded_means_nothing_to_compare() {
    let (env, _log) = env_with_log();
    let err = select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_000),
        None,
        &[],
    );
    assert!(
        matches!(err, Err(Error::NoResults { which: "base", .. })),
        "{err:?}"
    );

    record_now(&env, 1_000_000_000);
    let err = select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_100),
        None,
        &[],
    );
    assert!(
        matches!(err, Err(Error::NoResults { which: "base", .. })),
        "one run has no previous: {err:?}"
    );
}

#[test]
fn comparing_a_run_with_itself_is_an_error() {
    let (env, _log) = env_with_log();
    record_now(&env, 1_000_000_000);
    let err = select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_100),
        None,
        &["latest".to_owned(), "latest".to_owned()],
    );
    assert!(matches!(err, Err(Error::SameResults(_))), "{err:?}");
}

#[test]
fn a_rev_that_looks_like_a_file_is_still_a_rev() {
    let (env, _log) = env_with_log();
    let run = record_now(&env, 1_000_000_000);
    let err = select(
        &config("bench-results"),
        &env.workspace(),
        &env.tools(),
        &opts(),
        at(1_000_000_100),
        Some(run.path.to_str().expect("utf8")),
        &[],
    );
    assert!(matches!(err, Err(Error::NotAGitRev(_))), "{err:?}");
}

#[test]
fn rev_usage_errors() {
    let (env, _log) = env_with_log();
    let pick = |rev: &str, runs: &[&str]| {
        select(
            &config("bench-results"),
            &env.workspace(),
            &env.tools(),
            &opts(),
            at(1_000_000_000),
            Some(rev),
            &runs.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>(),
        )
    };
    assert!(matches!(
        pick("HEAD", &["latest", "latest"]),
        Err(Error::Usage(_))
    ));
    assert!(matches!(
        pick("no-such-rev", &[]),
        Err(Error::NotAGitRev(_))
    ));
}
