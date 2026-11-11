//! Text reports of results files and comparisons.

use std::path::Path;

use crate::{
    compare::Comparison,
    fmt::{change, human},
    schema::{Estimate, ResultsFile},
    table,
};

/// The two lines naming the compared runs and what counts as a regression.
#[must_use]
pub fn comparison_header(base: &Path, head: &Path, threshold: f64) -> String {
    format!(
        "base: {}\nhead: {}\nfail above: {threshold}% and non overlapping intervals",
        base.display(),
        head.display()
    )
}

/// A table with the base and head time, the change and the verdict of every
/// benchmark of `comparison`.
#[must_use]
pub fn comparison(cmp: &Comparison) -> String {
    let time = |estimate: &Option<Estimate>| {
        estimate
            .as_ref()
            .map_or_else(|| "-".to_owned(), |e| human(e.typical, &e.unit))
    };
    let header = ["benchmark", "base", "head", "change", "verdict"].map(str::to_owned);
    let rows: Vec<Vec<String>> = std::iter::once(header.to_vec())
        .chain(cmp.rows.iter().map(|row| {
            vec![
                row.id.clone(),
                time(&row.base),
                time(&row.head),
                row.change.map(change).unwrap_or_default(),
                row.verdict.label().to_owned(),
            ]
        }))
        .collect();
    table::render(&rows)
}

/// A table of every benchmark in `file` with its typical time and the bounds
/// of its confidence interval.
#[must_use]
pub fn summary(file: &ResultsFile) -> String {
    let header = ["benchmark", "typical", "lower", "upper"].map(str::to_owned);
    let rows: Vec<Vec<String>> = std::iter::once(header.to_vec())
        .chain(file.benchmarks.iter().map(|(id, e)| {
            vec![
                id.clone(),
                human(e.typical, &e.unit),
                human(e.lower, &e.unit),
                human(e.upper, &e.unit),
            ]
        }))
        .collect();
    table::render(&rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = include_str!("../tests/fixtures/schema-v1.json");

    #[test]
    fn summarizes_a_results_file() {
        let file: ResultsFile = serde_json::from_str(V1).expect("fixture");
        assert_eq!(
            summary(&file),
            "benchmark  typical  lower    upper\nadd        0.25 ns  0.25 ns  0.25 ns"
        );
    }

    #[test]
    fn comparison_table_shows_changes_and_verdicts() {
        let base: ResultsFile = serde_json::from_str(V1).expect("fixture");
        let mut head = base.clone();
        let slower = head.benchmarks.get_mut("add").expect("add");
        slower.typical *= 1.5;
        slower.lower *= 1.5;
        slower.upper *= 1.5;
        let fresh = base.benchmarks["add"].clone();
        head.benchmarks.insert("zzz".into(), fresh);

        let cmp = crate::compare::compare(&base, &head, 5.0);
        assert_eq!(
            comparison(&cmp),
            "benchmark  base     head     change  verdict\n\
             add        0.25 ns  0.38 ns  +50%    REGRESSED\n\
             zzz        -        0.25 ns          new"
        );
    }

    #[test]
    fn header_names_both_runs_and_the_rule() {
        assert_eq!(
            comparison_header(Path::new("/r/a.json"), Path::new("/r/b.json"), 5.0),
            "base: /r/a.json\nhead: /r/b.json\nfail above: 5% and non overlapping intervals"
        );
        assert!(
            comparison_header(Path::new("a"), Path::new("b"), 2.5).contains("fail above: 2.5%")
        );
    }

    #[test]
    fn benchmarks_are_listed_sorted_by_id() {
        let mut file: ResultsFile = serde_json::from_str(V1).expect("fixture");
        let add = file.benchmarks["add"].clone();
        file.benchmarks.insert("aaa".into(), add);
        let ids: Vec<String> = summary(&file)
            .lines()
            .skip(1)
            .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
            .collect();
        assert_eq!(ids, ["aaa", "add"]);
    }
}
