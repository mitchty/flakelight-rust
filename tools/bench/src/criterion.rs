//! Parsing of `cargo criterion --message-format=json` output, one json object
//! per line.
//!
//! Only the parts of the stream this tool records are modeled, everything
//! else criterion adds is ignored on purpose so new fields don't break us.

use serde::Deserialize;

use crate::error::Error;

/// A confidence interval criterion computed for a statistic.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Stat {
    /// Point estimate.
    pub estimate: f64,
    /// Lower bound of the confidence interval.
    pub lower_bound: f64,
    /// Upper bound of the confidence interval.
    pub upper_bound: f64,
    /// Unit of the numbers above, `ns` for time measurements.
    pub unit: String,
}

/// The `benchmark-complete` message, sent once per finished benchmark.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BenchmarkComplete {
    /// Benchmark identifier, includes the group for grouped benchmarks.
    pub id: String,
    /// Slope if criterion could measure it, mean otherwise.
    pub typical: Stat,
    /// Mean.
    pub mean: Stat,
    /// Median.
    pub median: Stat,
    /// Median absolute deviation.
    pub median_abs_dev: Stat,
}

/// Every message criterion can send. Only the one we care about is kept.
#[derive(Debug, Deserialize)]
#[serde(tag = "reason")]
enum Message {
    #[serde(rename = "benchmark-complete")]
    BenchmarkComplete(Box<BenchmarkComplete>),
    #[serde(other)]
    Other,
}

/// Pulls the finished benchmarks out of criterion's json output. Blank lines
/// and other message kinds, like `group-complete`, are skipped.
///
/// # Errors
///
/// [`Error::CriterionJson`] with the 1 based line number for any line that is
/// not a json message at all.
///
/// # Examples
///
/// ```
/// use flakelight_rust_bench::criterion::parse_messages;
///
/// let out = r#"{"reason":"group-complete","group_name":"x","benchmarks":[]}"#;
/// assert!(parse_messages(out).unwrap().is_empty());
/// ```
pub fn parse_messages(output: &str) -> Result<Vec<BenchmarkComplete>, Error> {
    output
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| {
            serde_json::from_str::<Message>(line).map_err(|source| Error::CriterionJson {
                line: index + 1,
                source,
            })
        })
        .filter_map(|message| match message {
            Ok(Message::BenchmarkComplete(done)) => Some(Ok(*done)),
            Ok(Message::Other) => None,
            Err(err) => Some(Err(err)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real output of `cargo criterion -p libonly --message-format=json`.
    const REAL: &str = include_str!("../tests/fixtures/criterion-libonly.jsonl");

    #[test]
    fn parses_real_criterion_output() {
        let done = parse_messages(REAL).expect("fixture is valid");
        assert_eq!(done.len(), 1, "group-complete must be skipped");
        let first = &done[0];
        assert_eq!(first.id, "add");
        assert_eq!(first.typical.unit, "ns");
        assert!((first.typical.estimate - 0.230_603_429_940_328_73).abs() < 1e-12);
        assert!(first.typical.lower_bound < first.typical.estimate);
        assert!(first.typical.estimate < first.typical.upper_bound);
        assert!((first.median_abs_dev.estimate - 0.002_732_418_124_958_045).abs() < 1e-12);
    }

    #[test]
    fn skips_blank_lines_and_unknown_reasons() {
        let out = "\n{\"reason\":\"something-new\",\"x\":1}\n   \n";
        assert!(parse_messages(out).expect("valid").is_empty());
    }

    #[test]
    fn reports_the_bad_line_number() {
        let out = format!("{}\nnot json\n", REAL.lines().next().unwrap_or_default());
        let err = parse_messages(&out).expect_err("line 2 is garbage");
        assert!(matches!(err, Error::CriterionJson { line: 2, .. }));
    }

    #[test]
    fn a_benchmark_missing_stats_is_an_error() {
        let out = r#"{"reason":"benchmark-complete","id":"x"}"#;
        assert!(matches!(
            parse_messages(out),
            Err(Error::CriterionJson { line: 1, .. })
        ));
    }
}
