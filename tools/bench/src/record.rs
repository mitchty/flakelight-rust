//! Running the benchmarks and recording the results.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::SystemTime,
};

use crate::{
    cmd,
    config::Config,
    criterion::parse_messages,
    error::Error,
    git, preflight,
    schema::{Machine, ResultsFile},
    time::format_utc_compact,
    tools::Tools,
    workspace::Workspace,
};

/// How a `run` was asked to behave, beyond what the [`Config`] says.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOptions {
    /// Replaces the generated machine id, see [`Machine::detect`].
    pub machine_id: Option<String>,
    /// Extra args handed to `cargo criterion`, e.g. a benchmark name filter.
    pub extra_args: Vec<String>,
    /// `false` runs `cargo criterion` as is and records nothing.
    pub record: bool,
    /// Sets `CARGO_TARGET_DIR` for cargo, `None` leaves cargo to decide.
    pub target_dir: Option<PathBuf>,
    /// What to do about a machine that isn't quiet before recording. Not
    /// looked at for unrecorded runs.
    pub preflight: preflight::Mode,
    /// Machine readings to use instead of probing the real one, for tests.
    pub readings: Option<preflight::Readings>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            machine_id: None,
            extra_args: Vec::new(),
            record: true,
            target_dir: None,
            preflight: preflight::Mode::Skip,
            readings: None,
        }
    }
}

/// A run that was written to disk.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    /// Where the results file went.
    pub path: PathBuf,
    /// What was written.
    pub file: ResultsFile,
}

/// `cargo criterion` for `cfg`, not yet started.
fn criterion_command(cfg: &Config, ws: &Workspace, tools: &Tools, opts: &RunOptions) -> Command {
    let mut command = Command::new(&tools.cargo);
    command
        .arg("criterion")
        .args(cfg.cargo_args.split_whitespace())
        .args(&opts.extra_args)
        .current_dir(&ws.root)
        .stderr(Stdio::inherit());
    if let Some(dir) = &opts.target_dir {
        command.env("CARGO_TARGET_DIR", dir);
    }
    command
}

/// Runs the benchmarks of `cfg` in `ws` and records the results, unless
/// `opts.record` is off in which case `cargo criterion` just runs and `None`
/// is returned. See [`record`].
///
/// # Errors
///
/// Everything [`record`] returns, and [`Error::Spawn`] or
/// [`Error::CommandFailed`] for the unrecorded run.
pub fn run(
    cfg: &Config,
    ws: &Workspace,
    tools: &Tools,
    opts: &RunOptions,
    now: SystemTime,
) -> Result<Option<Recorded>, Error> {
    if opts.record {
        return record(cfg, ws, tools, opts, now).map(Some);
    }

    let mut command = criterion_command(cfg, ws, tools, opts);
    let described = cmd::describe(&tools.cargo, &command.get_args().collect::<Vec<_>>());
    let status = command.status().map_err(|source| Error::Spawn {
        command: described.clone(),
        source,
    })?;
    if status.success() {
        Ok(None)
    } else {
        Err(Error::CommandFailed {
            command: described,
            status,
        })
    }
}

/// Runs the benchmarks of `cfg` in `ws` and records the results under
/// `results_dir/NAME/MACHINE/`. Nothing is written unless criterion succeeded
/// and reported at least one benchmark.
///
/// criterion's own progress output on stderr is passed through while it runs.
///
/// # Errors
///
/// [`Error::NotQuiet`] if strict preflight is on and the machine is busy,
/// [`Error::Spawn`] or [`Error::CommandFailed`] if cargo can't be run or
/// fails, [`Error::CriterionJson`] or [`Error::NoBenchmarks`] if its output is
/// unusable, otherwise whatever git or writing the file fail with.
pub fn record(
    cfg: &Config,
    ws: &Workspace,
    tools: &Tools,
    opts: &RunOptions,
    now: SystemTime,
) -> Result<Recorded, Error> {
    if opts.preflight != preflight::Mode::Skip {
        let readings = opts.readings.clone().unwrap_or_else(preflight::probe);
        preflight::check(opts.preflight, &readings)?;
    }

    let mut command = criterion_command(cfg, ws, tools, opts);
    let described = cmd::describe(&tools.cargo, &command.get_args().collect::<Vec<_>>());

    // json mode makes criterion print its machine readable stream on stdout.
    let output = command
        .arg("--message-format=json")
        .stdout(Stdio::piped())
        .output()
        .map_err(|source| Error::Spawn {
            command: described.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(Error::CommandFailed {
            command: described,
            status: output.status,
        });
    }
    let done = parse_messages(&String::from_utf8_lossy(&output.stdout))?;
    if done.is_empty() {
        return Err(Error::NoBenchmarks);
    }

    let results_base = ws.resolve(&cfg.results_dir);
    let git = git::info(tools, &ws.root, results_base.strip_prefix(&ws.root).ok())?;
    let machine = Machine::detect(tools, opts.machine_id.as_deref());
    let file = ResultsFile::new(
        &cfg.name,
        format_utc_compact(now),
        &cfg.cargo_args,
        git,
        machine,
        &done,
    );
    let path = results_base
        .join(&cfg.name)
        .join(&file.machine.id)
        .join(file.file_name());
    file.write(&path)?;
    Ok(Recorded { path, file })
}

/// Like [`record`] but for the commit `rev` instead of the working tree. It is
/// benchmarked in a throwaway git worktree that shares this workspace's cargo
/// target directory, so the expensive bench profile deps are reused, and the
/// results land in this workspace's results directory. The worktree is removed
/// afterwards, also when the benchmarks fail.
///
/// # Errors
///
/// [`Error::NotAGitRev`] if `rev` isn't a commit, otherwise what [`record`]
/// and git fail with.
pub fn record_rev(
    cfg: &Config,
    ws: &Workspace,
    tools: &Tools,
    opts: &RunOptions,
    now: SystemTime,
    rev: &str,
) -> Result<Recorded, Error> {
    let sha = git::resolve_commit(tools, &ws.root, rev)?
        .ok_or_else(|| Error::NotAGitRev(rev.to_owned()))?;

    // Same spot inside the worktree as the workspace is in the checkout.
    let toplevel = git::toplevel(tools, &ws.root)?;
    let relative = ws
        .root
        .strip_prefix(&toplevel)
        .map_err(|_| Error::OutsideRepo {
            workspace: ws.root.clone(),
            toplevel: toplevel.clone(),
        })?;

    let target_dir = match &opts.target_dir {
        Some(dir) => dir.clone(),
        None => ws.target_dir(tools)?,
    };
    let worktree = git::Worktree::add(tools, &ws.root, &sha)?;

    let worktree_ws = Workspace::at(worktree.path().join(relative));
    if !worktree_ws.root.is_dir() {
        return Err(Error::Usage(format!(
            "{} does not exist at {rev}",
            relative.display()
        )));
    }
    let cfg = Config {
        results_dir: ws.resolve(&cfg.results_dir),
        ..cfg.clone()
    };
    let opts = RunOptions {
        target_dir: Some(target_dir),
        record: true,
        ..opts.clone()
    };
    record(&cfg, &worktree_ws, tools, &opts, now)
}
