//! The results file, one per recorded run.
//!
//! The json layout is a stable contract, files are meant to be committed and
//! compared across tool versions, so it carries a `schema` number that
//! [`ResultsFile::read`] checks.

use std::{collections::BTreeMap, fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::{SCHEMA_VERSION, criterion::BenchmarkComplete, error::Error};

/// Number of characters of the git revision used in file names.
const SHORT_REV_LEN: usize = 10;

/// Where the benchmarked code came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitInfo {
    /// Full commit hash of `HEAD`.
    pub rev: String,
    /// Whether tracked files differed from `HEAD`, not counting the results
    /// directory itself.
    pub dirty: bool,
}

/// What the benchmarks ran on. Numbers from different machines should not be
/// compared, this is how the tool tells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    /// Stable id, names the results directory.
    pub id: String,
    /// `uname -s`.
    pub os: String,
    /// `uname -r`.
    pub kernel: String,
    /// `uname -m`.
    pub arch: String,
    /// Cpu model or `unknown`.
    pub cpu: String,
    /// Logical cpus if known.
    pub cpus: Option<u32>,
    /// Physical memory in bytes if known.
    pub mem_bytes: Option<u64>,
    /// `rustc --version`.
    pub rustc: String,
}

/// Summary of one benchmark, a flattened [`BenchmarkComplete`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    /// Unit of every number here, `ns` for time.
    pub unit: String,
    /// Slope if criterion could measure it, mean otherwise.
    pub typical: f64,
    /// Lower bound of the confidence interval of `typical`.
    pub lower: f64,
    /// Upper bound of the confidence interval of `typical`.
    pub upper: f64,
    /// Mean.
    pub mean: f64,
    /// Median.
    pub median: f64,
    /// Median absolute deviation.
    pub median_abs_dev: f64,
}

impl From<&BenchmarkComplete> for Estimate {
    fn from(done: &BenchmarkComplete) -> Self {
        Self {
            unit: done.typical.unit.clone(),
            typical: done.typical.estimate,
            lower: done.typical.lower_bound,
            upper: done.typical.upper_bound,
            mean: done.mean.estimate,
            median: done.median.estimate,
            median_abs_dev: done.median_abs_dev.estimate,
        }
    }
}

/// A recorded run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultsFile {
    /// Layout version, see [`SCHEMA_VERSION`].
    pub schema: u32,
    /// `benchmarks.NAME` this came from.
    pub name: String,
    /// UTC time as `YYYYMMDDTHHMMSSZ`.
    pub recorded_at: String,
    /// The cargo args that selected the benchmarks.
    pub cargo_args: String,
    /// Code under test.
    pub git: GitInfo,
    /// Hardware and toolchain.
    pub machine: Machine,
    /// Benchmark id to its summary, sorted by id.
    pub benchmarks: BTreeMap<String, Estimate>,
}

impl ResultsFile {
    /// Builds the file for a finished run.
    #[must_use]
    pub fn new(
        name: &str,
        recorded_at: String,
        cargo_args: &str,
        git: GitInfo,
        machine: Machine,
        done: &[BenchmarkComplete],
    ) -> Self {
        Self {
            schema: SCHEMA_VERSION,
            name: name.to_owned(),
            recorded_at,
            cargo_args: cargo_args.to_owned(),
            git,
            machine,
            benchmarks: done
                .iter()
                .map(|d| (d.id.clone(), Estimate::from(d)))
                .collect(),
        }
    }

    /// File name to record this run under: time sorts first so a directory
    /// listing is chronological, then the short revision, then `-dirty` if the
    /// tree was.
    ///
    /// ```
    /// # use flakelight_rust_bench::schema::*;
    /// # use std::collections::BTreeMap;
    /// let file = ResultsFile {
    ///     schema: 1,
    ///     name: "x".into(),
    ///     recorded_at: "20261110T234843Z".into(),
    ///     cargo_args: String::new(),
    ///     git: GitInfo { rev: "679c6e7c62a975050110d1039be5b0df71d23baa".into(), dirty: true },
    ///     machine: Machine {
    ///         id: "m".into(), os: "Linux".into(), kernel: "6".into(), arch: "x86_64".into(),
    ///         cpu: "unknown".into(), cpus: None, mem_bytes: None, rustc: "rustc".into(),
    ///     },
    ///     benchmarks: BTreeMap::new(),
    /// };
    /// assert_eq!(file.file_name(), "20261110T234843Z-679c6e7c62-dirty.json");
    /// ```
    #[must_use]
    pub fn file_name(&self) -> String {
        let short: String = self.git.rev.chars().take(SHORT_REV_LEN).collect();
        let dirty = if self.git.dirty { "-dirty" } else { "" };
        format!("{}-{short}{dirty}.json", self.recorded_at)
    }

    /// Reads and validates a results file.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it can't be read, [`Error::Json`] if it is not a
    /// results file, [`Error::UnsupportedSchema`] if it was written by a
    /// schema other than [`SCHEMA_VERSION`].
    pub fn read(path: &Path) -> Result<Self, Error> {
        let text = fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?;
        let file: Self = serde_json::from_str(&text).map_err(|source| Error::Json {
            path: path.to_owned(),
            source,
        })?;
        if file.schema != SCHEMA_VERSION {
            return Err(Error::UnsupportedSchema {
                path: path.to_owned(),
                found: file.schema,
                expected: SCHEMA_VERSION,
            });
        }
        Ok(file)
    }

    /// Writes the file as indented json with a trailing newline, creating
    /// parent directories as needed.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if a directory or the file can't be written.
    pub fn write(&self, path: &Path) -> Result<(), Error> {
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        let mut text = serde_json::to_string_pretty(self).map_err(|source| Error::Json {
            path: path.to_owned(),
            source,
        })?;
        text.push('\n');
        fs::write(path, text).map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::criterion::parse_messages;

    /// A file written by the original shell script version of this tool, the
    /// format has to keep reading.
    const V1: &str = include_str!("../tests/fixtures/schema-v1.json");
    const CRITERION: &str = include_str!("../tests/fixtures/criterion-libonly.jsonl");

    fn machine() -> Machine {
        Machine {
            id: "testbox".into(),
            os: "Linux".into(),
            kernel: "6.1".into(),
            arch: "x86_64".into(),
            cpu: "unknown".into(),
            cpus: Some(4),
            mem_bytes: None,
            rustc: "rustc 0.0.0".into(),
        }
    }

    fn sample(dirty: bool) -> ResultsFile {
        let done = parse_messages(CRITERION).expect("fixture is valid");
        ResultsFile::new(
            "libonly",
            "20010909T014640Z".into(),
            "-p libonly",
            GitInfo {
                rev: "679c6e7c62a975050110d1039be5b0df71d23baa".into(),
                dirty,
            },
            machine(),
            &done,
        )
    }

    #[test]
    fn reads_what_the_shell_version_wrote() {
        let file: ResultsFile = serde_json::from_str(V1).expect("v1 fixture");
        assert_eq!(file.schema, 1);
        assert_eq!(file.machine.cpu, "Apple M4 Max");
        assert_eq!(file.machine.cpus, Some(16));
        assert_eq!(file.machine.mem_bytes, Some(137_438_953_472));
        assert!(file.git.dirty);
        let add = &file.benchmarks["add"];
        assert_eq!(add.unit, "ns");
        assert!(add.lower < add.typical && add.typical < add.upper);
    }

    #[test]
    fn unknown_cpus_and_mem_are_null_in_json() {
        let file = sample(false);
        let json = serde_json::to_value(&file).expect("serializes");
        assert_eq!(json["machine"]["mem_bytes"], serde_json::Value::Null);
        assert_eq!(json["machine"]["cpus"], 4);
    }

    #[test]
    fn new_flattens_criterion_results() {
        let file = sample(false);
        assert_eq!(file.schema, SCHEMA_VERSION);
        assert_eq!(file.benchmarks.len(), 1);
        let add = &file.benchmarks["add"];
        assert!((add.typical - 0.230_603_429_940_328_73).abs() < 1e-12);
        assert!((add.mean - 0.229_451_380_394_614_96).abs() < 1e-12);
    }

    #[test]
    fn file_names_sort_by_time_and_mark_dirty() {
        assert_eq!(
            sample(false).file_name(),
            "20010909T014640Z-679c6e7c62.json"
        );
        assert_eq!(
            sample(true).file_name(),
            "20010909T014640Z-679c6e7c62-dirty.json"
        );
    }

    #[test]
    fn short_revs_are_not_padded() {
        let mut file = sample(false);
        file.git.rev = "abc".into();
        assert_eq!(file.file_name(), "20010909T014640Z-abc.json");
    }

    #[test]
    fn write_then_read_roundtrips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("deep/er/run.json");
        let file = sample(true);
        file.write(&path).expect("write creates parents");
        assert!(
            fs::read_to_string(&path)
                .expect("readable")
                .ends_with("}\n"),
            "trailing newline"
        );
        assert_eq!(ResultsFile::read(&path).expect("read back"), file);
    }

    #[test]
    fn rejects_other_schema_versions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("run.json");
        let mut file = sample(false);
        file.schema = 99;
        file.write(&path).expect("write");
        assert!(matches!(
            ResultsFile::read(&path),
            Err(Error::UnsupportedSchema {
                found: 99,
                expected: SCHEMA_VERSION,
                ..
            })
        ));
    }

    #[test]
    fn read_reports_missing_and_garbage_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(matches!(
            ResultsFile::read(&dir.path().join("nope.json")),
            Err(Error::Io { .. })
        ));
        let bad = dir.path().join("bad.json");
        fs::write(&bad, "{}").expect("write");
        assert!(matches!(ResultsFile::read(&bad), Err(Error::Json { .. })));
    }
}
