//! Compact UTC timestamps for file names, without pulling in a date crate.

use std::time::{SystemTime, UNIX_EPOCH};

const SECS_PER_DAY: u64 = 86_400;

/// Formats `time` as `YYYYMMDDTHHMMSSZ` in UTC. Times before the unix epoch
/// are clamped to it.
///
/// ```
/// use std::time::{Duration, UNIX_EPOCH};
/// use flakelight_rust_bench::time::format_utc_compact;
///
/// assert_eq!(
///     format_utc_compact(UNIX_EPOCH + Duration::from_secs(1_000_000_000)),
///     "20010909T014640Z"
/// );
/// ```
#[must_use]
pub fn format_utc_compact(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let (year, month, day) = civil_from_days(secs / SECS_PER_DAY);
    let in_day = secs % SECS_PER_DAY;
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60,
    )
}

/// Days since 1970-01-01 to a (year, month, day) in the proleptic Gregorian
/// calendar, Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(secs: u64) -> String {
        format_utc_compact(UNIX_EPOCH + Duration::from_secs(secs))
    }

    #[test]
    fn epoch() {
        assert_eq!(at(0), "19700101T000000Z");
    }

    #[test]
    fn known_instants() {
        assert_eq!(at(1_000_000_000), "20010909T014640Z");
        assert_eq!(at(1_704_067_199), "20231231T235959Z");
        assert_eq!(at(1_704_067_200), "20240101T000000Z");
    }

    #[test]
    fn leap_days() {
        assert_eq!(at(951_782_400), "20000229T000000Z", "2000 is a leap year");
        assert_eq!(at(1_709_164_800), "20240229T000000Z");
        assert_eq!(at(1_709_164_800 + 86_400), "20240301T000000Z");
        // 2100 is not a leap year: Feb 28 is followed by Mar 1.
        assert_eq!(at(4_107_456_000), "21000228T000000Z");
        assert_eq!(at(4_107_456_000 + 86_400), "21000301T000000Z");
    }

    #[test]
    fn before_the_epoch_clamps() {
        let before = UNIX_EPOCH - Duration::from_secs(10);
        assert_eq!(format_utc_compact(before), "19700101T000000Z");
    }
}
