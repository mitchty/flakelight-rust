//! Comparing two recorded runs.
//!
//! A benchmark is a regression when it got slower than the threshold **and**
//! the confidence intervals of the two runs don't overlap. Noisy benchmarks
//! whose intervals touch are reported but never fail a check.

use std::{collections::BTreeSet, fmt};

use crate::schema::{Estimate, ResultsFile};

/// What a benchmark did between two runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Only in the head run.
    New,
    /// Only in the base run.
    Removed,
    /// Measured in different units, can't be compared.
    UnitMismatch,
    /// The base time is zero or not a number, so there is no percentage.
    Unmeasurable,
    /// Within the threshold, or faster/slower by less than the noise.
    Ok,
    /// Faster than the threshold with non overlapping intervals.
    Improved,
    /// Slower than the threshold but the intervals overlap.
    SlowerWithinNoise,
    /// Slower than the threshold with non overlapping intervals.
    Regressed,
}

impl Verdict {
    /// The word shown in reports.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Removed => "removed",
            Self::UnitMismatch => "unit mismatch",
            Self::Unmeasurable => "unmeasurable",
            Self::Ok => "ok",
            Self::Improved => "improved",
            Self::SlowerWithinNoise => "slower, within noise",
            Self::Regressed => "REGRESSED",
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One benchmark in a [`Comparison`].
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Benchmark id.
    pub id: String,
    /// Its estimate in the base run, if it ran there.
    pub base: Option<Estimate>,
    /// Its estimate in the head run, if it ran there.
    pub head: Option<Estimate>,
    /// Percent change of the typical time, positive is slower.
    pub change: Option<f64>,
    /// What to make of it.
    pub verdict: Verdict,
}

/// Every benchmark of two runs side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// One row per benchmark id in either run, sorted by id.
    pub rows: Vec<Row>,
    /// The regression threshold in percent this was judged with.
    pub threshold: f64,
    /// The runs were recorded on different machines, so none of this means
    /// much.
    pub different_machines: bool,
}

impl Comparison {
    /// How many benchmarks regressed.
    #[must_use]
    pub fn regressions(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.verdict == Verdict::Regressed)
            .count()
    }
}

/// Judges one benchmark, returning the percent change if there is one.
///
/// Exactly `threshold` percent is not past the threshold.
///
/// ```
/// use flakelight_rust_bench::compare::{judge, Verdict};
/// use flakelight_rust_bench::schema::Estimate;
///
/// let at = |typical: f64| Estimate {
///     unit: "ns".into(), typical, lower: typical * 0.99, upper: typical * 1.01,
///     mean: typical, median: typical, median_abs_dev: 0.0,
/// };
/// let (change, verdict) = judge(&at(100.0), &at(120.0), 5.0);
/// assert_eq!(verdict, Verdict::Regressed);
/// assert!((change.unwrap_or_default() - 20.0).abs() < 1e-9);
/// ```
#[must_use]
pub fn judge(base: &Estimate, head: &Estimate, threshold: f64) -> (Option<f64>, Verdict) {
    if base.unit != head.unit {
        return (None, Verdict::UnitMismatch);
    }
    let change = (head.typical - base.typical) / base.typical * 100.0;
    if !change.is_finite() {
        return (None, Verdict::Unmeasurable);
    }

    let verdict = if change > threshold {
        if head.lower > base.upper {
            Verdict::Regressed
        } else {
            Verdict::SlowerWithinNoise
        }
    } else if change < -threshold && head.upper < base.lower {
        Verdict::Improved
    } else {
        Verdict::Ok
    };
    (Some(change), verdict)
}

/// Compares `head` against `base`, `threshold` is in percent.
#[must_use]
pub fn compare(base: &ResultsFile, head: &ResultsFile, threshold: f64) -> Comparison {
    let ids: BTreeSet<&String> = base
        .benchmarks
        .keys()
        .chain(head.benchmarks.keys())
        .collect();

    let rows = ids
        .into_iter()
        .map(|id| {
            let (b, h) = (base.benchmarks.get(id), head.benchmarks.get(id));
            let (change, verdict) = match (b, h) {
                (Some(b), Some(h)) => judge(b, h, threshold),
                (None, _) => (None, Verdict::New),
                (Some(_), None) => (None, Verdict::Removed),
            };
            Row {
                id: id.clone(),
                base: b.cloned(),
                head: h.cloned(),
                change,
                verdict,
            }
        })
        .collect();

    Comparison {
        rows,
        threshold,
        different_machines: base.machine.id != head.machine.id,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::schema::{GitInfo, Machine};

    /// An estimate with a 2% wide interval around `typical`.
    fn est(typical: f64) -> Estimate {
        Estimate {
            unit: "ns".into(),
            typical,
            lower: typical * 0.99,
            upper: typical * 1.01,
            mean: typical,
            median: typical,
            median_abs_dev: 0.0,
        }
    }

    /// An estimate with explicit interval bounds.
    fn est_with(typical: f64, lower: f64, upper: f64) -> Estimate {
        Estimate {
            lower,
            upper,
            ..est(typical)
        }
    }

    fn file(machine: &str, benchmarks: &[(&str, Estimate)]) -> ResultsFile {
        ResultsFile {
            schema: 1,
            name: "demo".into(),
            recorded_at: "20010909T014640Z".into(),
            cargo_args: String::new(),
            git: GitInfo {
                rev: "a".repeat(40),
                dirty: false,
            },
            machine: Machine {
                id: machine.into(),
                os: "Linux".into(),
                kernel: "6".into(),
                arch: "x86_64".into(),
                cpu: "unknown".into(),
                cpus: None,
                mem_bytes: None,
                rustc: "rustc".into(),
            },
            benchmarks: benchmarks
                .iter()
                .map(|(id, e)| ((*id).to_owned(), e.clone()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    #[test]
    fn a_big_slowdown_with_clear_intervals_is_a_regression() {
        let (change, verdict) = judge(&est(100.0), &est(120.0), 5.0);
        assert_eq!(verdict, Verdict::Regressed);
        assert!((change.expect("change") - 20.0).abs() < 1e-9);
    }

    #[test]
    fn a_slowdown_with_overlapping_intervals_is_only_noise() {
        // Wide intervals: head's lower bound (100) is below base's upper (140).
        let base = est_with(100.0, 60.0, 140.0);
        let head = est_with(110.0, 100.0, 120.0);
        assert_eq!(judge(&base, &head, 5.0).1, Verdict::SlowerWithinNoise);
    }

    #[test]
    fn touching_intervals_count_as_overlapping() {
        let base = est_with(100.0, 95.0, 105.0);
        let head = est_with(110.0, 105.0, 115.0);
        assert_eq!(
            judge(&base, &head, 5.0).1,
            Verdict::SlowerWithinNoise,
            "head.lower == base.upper is not strictly greater"
        );
    }

    #[test]
    fn a_big_speedup_with_clear_intervals_is_an_improvement() {
        let (change, verdict) = judge(&est(100.0), &est(80.0), 5.0);
        assert_eq!(verdict, Verdict::Improved);
        assert!((change.expect("change") + 20.0).abs() < 1e-9);
    }

    #[test]
    fn a_speedup_with_overlapping_intervals_is_just_ok() {
        let base = est_with(100.0, 60.0, 140.0);
        let head = est_with(90.0, 80.0, 100.0);
        assert_eq!(judge(&base, &head, 5.0).1, Verdict::Ok);
    }

    #[test]
    fn exactly_the_threshold_is_not_past_it() {
        assert_eq!(judge(&est(100.0), &est(105.0), 5.0).1, Verdict::Ok);
        assert_eq!(judge(&est(100.0), &est(95.0), 5.0).1, Verdict::Ok);
        assert_eq!(judge(&est(100.0), &est(105.1), 5.0).1, Verdict::Regressed);
        assert_eq!(judge(&est(100.0), &est(94.9), 5.0).1, Verdict::Improved);
    }

    #[test]
    fn a_zero_threshold_flags_any_clear_slowdown() {
        assert_eq!(judge(&est(100.0), &est(103.0), 0.0).1, Verdict::Regressed);
        assert_eq!(judge(&est(100.0), &est(100.0), 0.0).1, Verdict::Ok);
    }

    #[test]
    fn different_units_cannot_be_compared() {
        let mut head = est(100.0);
        head.unit = "cycles".into();
        assert_eq!(
            judge(&est(100.0), &head, 5.0),
            (None, Verdict::UnitMismatch)
        );
    }

    #[test]
    fn a_zero_base_has_no_percentage() {
        assert_eq!(
            judge(&est(0.0), &est(5.0), 5.0),
            (None, Verdict::Unmeasurable)
        );
        assert_eq!(
            judge(&est(0.0), &est(0.0), 5.0),
            (None, Verdict::Unmeasurable),
            "0/0"
        );
    }

    #[test]
    fn rows_cover_both_runs_sorted_by_id() {
        let base = file("m", &[("b", est(100.0)), ("gone", est(1.0))]);
        let head = file("m", &[("b", est(100.0)), ("a-new", est(1.0))]);
        let cmp = compare(&base, &head, 5.0);

        let seen: Vec<(&str, Verdict)> = cmp
            .rows
            .iter()
            .map(|r| (r.id.as_str(), r.verdict))
            .collect();
        assert_eq!(
            seen,
            [
                ("a-new", Verdict::New),
                ("b", Verdict::Ok),
                ("gone", Verdict::Removed)
            ]
        );
        assert_eq!(cmp.rows[0].base, None);
        assert!(cmp.rows[0].head.is_some());
        assert!(cmp.rows[2].head.is_none());
        assert_eq!(cmp.rows[1].change, Some(0.0));
    }

    #[test]
    fn regressions_are_counted() {
        let base = file(
            "m",
            &[("a", est(100.0)), ("b", est(100.0)), ("c", est(100.0))],
        );
        let head = file(
            "m",
            &[("a", est(200.0)), ("b", est(300.0)), ("c", est(100.0))],
        );
        let cmp = compare(&base, &head, 5.0);
        assert_eq!(cmp.regressions(), 2);
        assert!((cmp.threshold - 5.0).abs() < f64::EPSILON);
    }

    #[test]
    fn no_overlap_in_benchmarks_means_nothing_regressed() {
        let cmp = compare(
            &file("m", &[("a", est(1.0))]),
            &file("m", &[("b", est(1.0))]),
            5.0,
        );
        assert_eq!(cmp.regressions(), 0);
        assert_eq!(cmp.rows.len(), 2);
    }

    #[test]
    fn different_machines_are_flagged() {
        let a = file("box-a", &[("x", est(1.0))]);
        let b = file("box-b", &[("x", est(1.0))]);
        assert!(compare(&a, &b, 5.0).different_machines);
        assert!(!compare(&a, &a, 5.0).different_machines);
    }

    #[test]
    fn verdict_labels() {
        assert_eq!(Verdict::Regressed.to_string(), "REGRESSED");
        assert_eq!(
            Verdict::SlowerWithinNoise.to_string(),
            "slower, within noise"
        );
        assert_eq!(Verdict::UnitMismatch.label(), "unit mismatch");
    }
}
