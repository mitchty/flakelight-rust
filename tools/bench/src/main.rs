//! `flakelight-rust-bench` binary, see the library docs.

use std::process::ExitCode;

use clap::Parser;
use color_eyre::{config::HookBuilder, eyre::Result};
use flakelight_rust_bench::cli::Cli;

fn main() -> Result<ExitCode> {
    // The errors people hit are things like "no results recorded yet", the
    // source location and the backtrace hint only get in the way.
    HookBuilder::default()
        .display_location_section(false)
        .display_env_section(false)
        .install()?;
    Cli::parse().execute()
}
