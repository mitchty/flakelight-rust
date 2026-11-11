//! Deciding which two recorded runs a `compare` or `check` looks at.

use std::{path::PathBuf, time::SystemTime};

use crate::{
    config::Config,
    error::Error,
    machine,
    record::{self, RunOptions},
    store::ResultsDir,
    tools::Tools,
    workspace::Workspace,
};

/// The two runs to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// The run to compare against.
    pub base: PathBuf,
    /// The run being judged.
    pub head: PathBuf,
}

/// Picks the runs to compare.
///
/// Without `rev`, `runs` is `[BASE [HEAD]]` and defaults to `previous` and
/// `latest`. Each one is anything [`ResultsDir::resolve`] understands.
///
/// With `rev`, base is the clean run recorded at that commit. If there isn't
/// one yet the commit is benchmarked right now in a throwaway worktree, see
/// [`record::record_rev`]. `runs` is then just `[HEAD]`, which defaults to the
/// newest run that isn't the base.
///
/// # Errors
///
/// [`Error::NoResults`] if there is nothing to compare, [`Error::SameResults`]
/// if both sides are the same file, [`Error::Usage`] for more than one run
/// with `rev`, otherwise what resolving and benchmarking fail with.
pub fn select(
    cfg: &Config,
    ws: &Workspace,
    tools: &Tools,
    opts: &RunOptions,
    now: SystemTime,
    rev: Option<&str>,
    runs: &[String],
) -> Result<Selection, Error> {
    let machine_id = machine::resolve_id(opts.machine_id.as_deref());
    let store = ResultsDir::new(ws, cfg, &machine_id);
    let no_results = |which| Error::NoResults {
        which,
        dir: store.path().to_owned(),
    };
    let find = |selector: &str, which| {
        store
            .resolve(tools, ws, selector)?
            .ok_or_else(|| no_results(which))
    };

    let (base, head) = if let Some(rev) = rev {
        if runs.len() > 1 {
            return Err(Error::Usage(
                "with --rev only the run to compare against it can be given".to_owned(),
            ));
        }

        let base = match store.at_rev(tools, ws, rev)? {
            Some(recorded) => recorded,
            None => {
                eprintln!("no recorded run for {rev} on {machine_id}, benchmarking it now");
                record::record_rev(cfg, ws, tools, opts, now, rev)?.path
            }
        };
        // Benchmarking the rev just made it the newest run, so the default head
        // is the newest one that isn't it.
        let head = match runs.first().map(String::as_str) {
            None | Some("latest") => store
                .list()?
                .into_iter()
                .rev()
                .find(|run| *run != base)
                .ok_or_else(|| no_results("head"))?,
            Some(selector) => find(selector, "head")?,
        };
        (base, head)
    } else {
        let base = find(runs.first().map_or("previous", String::as_str), "base")?;
        let head = find(runs.get(1).map_or("latest", String::as_str), "head")?;
        (base, head)
    };

    if base == head {
        return Err(Error::SameResults(base));
    }
    Ok(Selection { base, head })
}
