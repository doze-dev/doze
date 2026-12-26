//! An index's serial as the time it says. The registry writes when it signed, `YYYYMMDDhhmmss` in UTC, so a number that
//! is no such time was never a serial, and one of the far future says that a clock was wrong and not that an index is new.

use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400;

/// The time a serial says, in seconds since 1970; `None` when it says none.
pub fn time(serial: i64) -> Option<i64> {
    let part = |scale: i64, size: i64| (serial / scale) % size;
    let (year, month, day) = (
        serial / 10_000_000_000,
        part(100_000_000, 100),
        part(1_000_000, 100),
    );
    let (h, m, s) = (part(10_000, 100), part(100, 100), part(1, 100));
    let fits = (2000..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && h < 24
        && m < 60
        && s < 60;
    // Days since 1970 of a date (Howard Hinnant's days_from_civil), the year counted from March.
    let (y, mp) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * mp + 2) / 5 + day - 1 - 719_468;
    fits.then_some(days * DAY + h * 3600 + m * 60 + s)
}

/// Whether to believe a serial that was seen earlier, now that `served` is: not when it is more than a day ahead of
/// this machine's clock and of `served` too. An index signed by a wrong clock would otherwise be the newest for ever.
/// One that is ahead of the clock alone is believed: then it may be this machine's clock that is behind.
pub fn believable(seen: i64, served: i64, now: SystemTime) -> bool {
    let clock = now
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or_default();
    let newest = time(served).map_or(clock, |t| t.max(clock));
    time(seen).is_some_and(|t| t <= newest.saturating_add(DAY))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_serial_is_a_time_or_none() {
        assert_eq!(time(19_700_101_000_000), None);
        assert_eq!(time(20_000_101_000_000), Some(946_684_800));
        assert_eq!(time(20_261_226_143_005), Some(1_798_295_405));
        assert_eq!(
            time(20_280_301_000_000).unwrap() - time(20_280_228_000_000).unwrap(),
            2 * DAY
        );
        for no in [
            0,
            1,
            -20_261_226_143_005,
            20_261_326_143_005,
            20_261_200_143_005,
            20_261_226_243_005,
            20_261_226_143_060,
            20_269_999_999_999,
            i64::MAX,
            i64::MIN,
        ] {
            assert_eq!(time(no), None, "{no}");
        }
    }

    #[test]
    fn a_serial_ahead_of_the_clock_and_of_what_is_served_is_not_believed() {
        let at = |serial| UNIX_EPOCH + Duration::from_secs(time(serial).unwrap().unsigned_abs());
        let now = at(20_261_226_120_000);
        let served = 20_261_225_000_000;
        assert!(believable(20_261_226_000_000, served, now));
        assert!(believable(20_261_227_110_000, served, now));
        assert!(!believable(20_261_227_130_000, served, now));
        assert!(!believable(i64::MAX, served, now));
        // The clock is a year behind, and the registry goes on from what was seen.
        let behind = at(20_251_226_120_000);
        assert!(believable(20_261_226_000_000, served, behind));
        assert!(!believable(20_261_229_000_000, served, behind));
    }
}
