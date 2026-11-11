//! Benchmark, size and profiling helper for the apps flakelight-rust generates
//! from `benchmarks.NAME`.
//!
//! Today it runs `cargo criterion` and records the results as json, see
//! [`record::run`], and compares recorded runs, see [`compare::compare`] and
//! [`select::select`]. The flakelight-rust backlog has what lands here next.

pub mod cli;
mod cmd;
pub mod compare;
pub mod config;
pub mod criterion;
pub mod error;
pub mod fmt;
pub mod git;
pub mod machine;
pub mod preflight;
pub mod profile;
pub mod record;
pub mod report;
pub mod schema;
pub mod select;
pub mod store;
pub mod table;
#[cfg(test)]
mod testutil;
pub mod time;
pub mod tools;
pub mod workspace;

/// Version of the results files this tool reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
