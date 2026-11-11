//! Errors the library returns. The binary turns these into `color_eyre`
//! reports.

use std::{path::PathBuf, process::ExitStatus};

/// Everything that can go wrong while recording or reading results.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A program could not be started at all, usually it is not in `PATH`.
    #[error("could not run `{command}`")]
    Spawn {
        /// The command line that was attempted.
        command: String,
        /// Why it could not start.
        #[source]
        source: std::io::Error,
    },

    /// A program ran but exited unsuccessfully.
    #[error("`{command}` failed: {status}")]
    CommandFailed {
        /// The command line that was run.
        command: String,
        /// How it exited.
        status: ExitStatus,
    },

    /// A line of `cargo criterion --message-format=json` was not json.
    #[error("cargo-criterion output line {line} is not valid json")]
    CriterionJson {
        /// 1 based line of the output.
        line: usize,
        /// What serde did not like.
        #[source]
        source: serde_json::Error,
    },

    /// Criterion ran but produced no benchmarks, so there is nothing to
    /// record.
    #[error("cargo-criterion reported no benchmark results, nothing recorded")]
    NoBenchmarks,

    /// `cargo locate-project` did not give back a usable manifest path.
    #[error("not inside a cargo workspace (cargo locate-project printed {0:?})")]
    NotInWorkspace(String),

    /// A results or config file is not the json this tool expects.
    #[error("{path}: not valid json for this tool")]
    Json {
        /// The offending file.
        path: PathBuf,
        /// What serde did not like.
        #[source]
        source: serde_json::Error,
    },

    /// A results file was written by a schema this tool does not know.
    #[error("{path}: results schema {found} is not supported, expected {expected}")]
    UnsupportedSchema {
        /// The offending file.
        path: PathBuf,
        /// What the file says it is.
        found: u32,
        /// What this tool reads and writes.
        expected: u32,
    },

    /// The machine is not quiet and strict preflight was asked for.
    #[error("the machine is not quiet and strict mode is on: {}", .0.join("; "))]
    NotQuiet(Vec<String>),

    /// A line of `cargo --message-format=json` output was not json.
    #[error("cargo output line {line} is not valid json")]
    CargoJson {
        /// 1 based line of the output.
        line: usize,
        /// What serde did not like.
        #[source]
        source: serde_json::Error,
    },

    /// Building the benchmarks produced no executable to profile.
    #[error("no bench executable found{}", .target.as_ref().map_or(String::new(), |t| format!(" named {t}")))]
    NoBenchExecutable {
        /// The bench target that was asked for, if any.
        target: Option<String>,
    },

    /// More than one bench executable and no way to tell which to profile.
    #[error("more than one bench executable ({0}), say which with --bench-target")]
    AmbiguousBench(String),

    /// There are no recorded runs to compare.
    #[error("no {which} results found in {dir}, run the bench app first")]
    NoResults {
        /// Which side of the comparison, `base` or `head`.
        which: &'static str,
        /// The directory that was searched.
        dir: PathBuf,
    },

    /// Base and head resolved to the same file.
    #[error("base and head are the same file ({0}), need two runs to compare")]
    SameResults(PathBuf),

    /// A results file path that does not exist.
    #[error("no such results file: {0}")]
    NoSuchResults(PathBuf),

    /// An argument that is neither a results file nor a git revision.
    #[error("not a results file or git rev: {0}")]
    NotResultsOrRev(String),

    /// A git revision that doesn't exist.
    #[error("not a git rev: {0}")]
    NotAGitRev(String),

    /// The cargo workspace isn't inside the git checkout it was found in.
    #[error("workspace {workspace} is not inside the git repository at {toplevel}")]
    OutsideRepo {
        /// The cargo workspace root.
        workspace: PathBuf,
        /// The git top level directory.
        toplevel: PathBuf,
    },

    /// The args don't make sense together.
    #[error("{0}")]
    Usage(String),

    /// `cargo metadata` printed something unexpected.
    #[error("could not read target_directory from cargo metadata")]
    CargoMetadata(#[source] serde_json::Error),

    /// Reading or writing a file failed.
    #[error("i/o error on {path}")]
    Io {
        /// The file or directory involved.
        path: PathBuf,
        /// The underlying io error.
        #[source]
        source: std::io::Error,
    },
}
