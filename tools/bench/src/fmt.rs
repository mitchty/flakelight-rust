//! Human friendly number formatting for the reports.

/// Formats a measurement. Nanoseconds are scaled to `us`, `ms` or `s`, other
/// units are printed as is. Rounded to two decimals with trailing zeros
/// dropped.
///
/// ```
/// use flakelight_rust_bench::fmt::human;
///
/// assert_eq!(human(1500.0, "ns"), "1.5 us");
/// assert_eq!(human(25_000_000.0, "ns"), "25 ms");
/// assert_eq!(human(12.0, "elem/s"), "12 elem/s");
/// ```
#[must_use]
pub fn human(value: f64, unit: &str) -> String {
    let (scaled, suffix) = if unit == "ns" {
        scale_ns(value)
    } else {
        (value, unit)
    };
    format!("{} {suffix}", round2(scaled))
}

/// Formats a percent change with an explicit sign for slowdowns, one decimal
/// and trailing zeros dropped. Anything that rounds to zero is just `0%`.
///
/// ```
/// use flakelight_rust_bench::fmt::change;
///
/// assert_eq!(change(20.0), "+20%");
/// assert_eq!(change(-3.1049), "-3.1%");
/// assert_eq!(change(-0.04), "0%");
/// ```
#[must_use]
pub fn change(percent: f64) -> String {
    let rounded = (percent * 10.0).round() / 10.0;
    if rounded == 0.0 {
        "0%".to_owned()
    } else if rounded > 0.0 {
        format!("+{rounded}%")
    } else {
        format!("{rounded}%")
    }
}

fn scale_ns(ns: f64) -> (f64, &'static str) {
    if ns >= 1e9 {
        (ns / 1e9, "s")
    } else if ns >= 1e6 {
        (ns / 1e6, "ms")
    } else if ns >= 1e3 {
        (ns / 1e3, "us")
    } else {
        (ns, "ns")
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_nanoseconds() {
        assert_eq!(human(0.253_279_794, "ns"), "0.25 ns");
        assert_eq!(human(999.0, "ns"), "999 ns");
        assert_eq!(human(1_000.0, "ns"), "1 us");
        assert_eq!(human(1_480.0, "ns"), "1.48 us");
        assert_eq!(human(25_000_000.0, "ns"), "25 ms");
        assert_eq!(human(1.0e9, "ns"), "1 s");
        assert_eq!(human(2.5e9, "ns"), "2.5 s");
    }

    #[test]
    fn leaves_other_units_alone() {
        assert_eq!(human(3.0, "cycles"), "3 cycles");
        assert_eq!(human(1234.5678, "bytes"), "1234.57 bytes");
    }

    #[test]
    fn changes_have_a_sign_and_one_decimal() {
        assert_eq!(change(20.0), "+20%");
        assert_eq!(change(0.6), "+0.6%");
        assert_eq!(change(3.0), "+3%");
        assert_eq!(change(-20.0), "-20%");
        assert_eq!(change(-3.1049), "-3.1%");
        assert_eq!(change(100.0), "+100%");
        assert_eq!(change(12.34), "+12.3%");
    }

    #[test]
    fn tiny_changes_are_zero_without_a_minus_sign() {
        assert_eq!(change(0.0), "0%");
        assert_eq!(change(-0.0), "0%");
        assert_eq!(change(0.04), "0%");
        assert_eq!(change(-0.04), "0%");
    }

    #[test]
    fn rounds_to_two_decimals() {
        assert_eq!(human(1_004.0, "ns"), "1 us");
        assert_eq!(human(1_006.0, "ns"), "1.01 us");
    }
}
