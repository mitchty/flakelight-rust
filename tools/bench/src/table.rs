//! Plain text tables, left aligned columns separated by two spaces.

/// Renders `rows` with every column padded to its widest cell. Rows can have
/// different lengths. Trailing whitespace is trimmed and there is no trailing
/// newline.
///
/// ```
/// use flakelight_rust_bench::table::render;
///
/// let rows = vec![
///     vec!["name".to_owned(), "time".to_owned()],
///     vec!["a".to_owned(), "1 us".to_owned()],
/// ];
/// assert_eq!(render(&rows), "name  time\na     1 us");
/// ```
#[must_use]
pub fn render(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();

    rows.iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(column, cell)| {
                    let width = widths.get(column).copied().unwrap_or(0);
                    format!("{cell:<width$}")
                })
                .collect::<Vec<_>>()
                .join("  ")
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str]) -> Vec<String> {
        cells.iter().map(|c| (*c).to_owned()).collect()
    }

    #[test]
    fn pads_to_the_widest_cell() {
        let rows = [
            row(&["benchmark", "typical"]),
            row(&["fast", "1.5 us"]),
            row(&["slow/group", "25 ms"]),
        ];
        assert_eq!(
            render(&rows),
            "benchmark   typical\nfast        1.5 us\nslow/group  25 ms"
        );
    }

    #[test]
    fn trims_trailing_padding_of_short_and_empty_cells() {
        let rows = [row(&["a", "b", "c"]), row(&["long", "", ""]), row(&["x"])];
        assert_eq!(render(&rows), "a     b  c\nlong\nx");
    }

    #[test]
    fn counts_characters_not_bytes() {
        let rows = [row(&["µs", "x"]), row(&["abc", "y"])];
        assert_eq!(render(&rows), "µs   x\nabc  y");
    }

    #[test]
    fn empty_input_is_empty() {
        assert_eq!(render(&[]), "");
    }
}
