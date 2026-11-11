//! The per benchmark config flakelight-rust generates from the nix
//! `benchmarks.NAME` options and hands to the tool as a json file.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::error::Error;

/// Settings of one `benchmarks.NAME` entry.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The `NAME`, names the results directory.
    pub name: String,
    /// Cargo args selecting the benchmarks, e.g. `-p NAME`. Split on
    /// whitespace, quoting is not supported.
    pub cargo_args: String,
    /// Percent slower before a benchmark counts as a regression.
    pub regression_threshold: f64,
    /// Where results go, relative to the cargo workspace root unless absolute.
    pub results_dir: PathBuf,
}

impl Config {
    /// Reads the config json at `path`.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it can't be read, [`Error::Json`] if it isn't a valid
    /// config, unknown fields included so typos in the nix side are caught.
    pub fn read(path: &Path) -> Result<Self, Error> {
        let text = fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?;
        serde_json::from_str(&text).map_err(|source| Error::Json {
            path: path.to_owned(),
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_str(text: &str) -> Result<Config, Error> {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        fs::write(&path, text).expect("write");
        Config::read(&path)
    }

    #[test]
    fn reads_what_nix_generates() {
        let cfg = read_str(
            r#"{"name":"sequencer","cargo_args":"-p sequencer",
                "regression_threshold":5,"results_dir":"bench-results"}"#,
        )
        .expect("valid");
        assert_eq!(cfg.name, "sequencer");
        assert_eq!(cfg.cargo_args, "-p sequencer");
        assert!((cfg.regression_threshold - 5.0).abs() < f64::EPSILON);
        assert_eq!(cfg.results_dir, PathBuf::from("bench-results"));
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let err = read_str(
            r#"{"name":"x","cargo_args":"","regression_threshold":5,
                "results_dir":"r","regresion_threshold":1}"#,
        );
        assert!(matches!(err, Err(Error::Json { .. })));
    }

    #[test]
    fn missing_fields_are_rejected() {
        assert!(matches!(
            read_str(r#"{"name":"x"}"#),
            Err(Error::Json { .. })
        ));
    }

    #[test]
    fn missing_file_is_an_io_error() {
        assert!(matches!(
            Config::read(Path::new("/definitely/not/here.json")),
            Err(Error::Io { .. })
        ));
    }
}
