//! The external programs this tool shells out to, in one place so tests can
//! point them at fakes.

use std::ffi::OsString;

/// Programs this tool runs. Defaults look them up in `PATH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    /// `cargo`, used for `cargo criterion` and `cargo locate-project`.
    pub cargo: OsString,
    /// `git`, for the revision and dirty state.
    pub git: OsString,
    /// `rustc`, only for its version string.
    pub rustc: OsString,
    /// `samply`, the default profiler.
    pub samply: OsString,
    /// `flamegraph` from cargo-flamegraph.
    pub flamegraph: OsString,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            cargo: "cargo".into(),
            git: "git".into(),
            rustc: "rustc".into(),
            samply: "samply".into(),
            flamegraph: "flamegraph".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_come_from_path() {
        let tools = Tools::default();
        assert_eq!(tools.cargo, "cargo");
        assert_eq!(tools.git, "git");
        assert_eq!(tools.rustc, "rustc");
        assert_eq!(tools.samply, "samply");
        assert_eq!(tools.flamegraph, "flamegraph");
    }
}
