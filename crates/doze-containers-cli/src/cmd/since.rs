//! `logs --since`: a moment in the forms Docker's takes, and the lines written after it. The engine's `container.logs` has
//! no such question (engine 0.1.11), so it is asked for the time of each line, and the line is judged by it here.

use crate::out::rfc3339;
use std::time::Duration;

/// Nanoseconds since the epoch.
type Moment = i64;
const SECOND: i64 = 1_000_000_000;

/// The moment `said` names, `now_ms` being now and `zone` this machine's seconds east of UTC: a time ago (`10m`, `1h30m`), a
/// date or time (`2026-12-29`, `2026-12-29T09:00`, `2026-12-29T09:00:00.5+02:00`), or seconds since the epoch.
pub(super) fn moment(said: &str, now_ms: u64, zone: i32) -> Option<Moment> {
    if let Some(ago) = duration(said) {
        return i64::try_from(now_ms)
            .ok()?
            .checked_mul(1_000_000)?
            .checked_sub(ago);
    }
    time(said, i64::from(zone)).or_else(|| seconds(said))
}

/// `1h30m`, `1.5h`, `300ms`: numbers each with its unit, as Go writes a duration.
fn duration(said: &str) -> Option<i64> {
    let (mut rest, mut sum) = (said, 0_i64);
    while !rest.is_empty() {
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let (number, after) = rest.split_at(end);
        let unit = after
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(after.len());
        let (unit, next) = after.split_at(unit);
        let nanos = match unit {
            "ns" => 1,
            "us" | "µs" | "μs" => 1_000,
            "ms" => 1_000_000,
            "s" => SECOND,
            "m" => 60 * SECOND,
            "h" => 3600 * SECOND,
            _ => return None,
        };
        sum = sum.checked_add(times(number, nanos)?)?;
        rest = next;
    }
    (!said.is_empty()).then_some(sum)
}

/// `1.5` times `unit`, in whole numbers.
fn times(number: &str, unit: i64) -> Option<i64> {
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    let whole: i64 = whole.parse().ok()?;
    Some(
        whole
            .checked_mul(unit)?
            .checked_add(fraction(part, unit)?)?,
    )
}

/// `.5` of `unit`; past nine digits the rest is let go.
fn fraction(digits: &str, unit: i64) -> Option<i64> {
    if digits.is_empty() {
        return Some(0);
    }
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let kept: String = digits.chars().take(9).collect();
    let of = 10_i128.pow(u32::try_from(kept.len()).ok()?);
    i64::try_from(kept.parse::<i128>().ok()? * i128::from(unit) / of).ok()
}

/// `1735462800` or `1735462800.123456789`.
fn seconds(said: &str) -> Option<Moment> {
    times(said, SECOND)
}

/// A date, or a date and a time, in `zone` unless it says its own.
fn time(said: &str, zone: i64) -> Option<Moment> {
    let mut date = said.get(..10)?.split('-').map(|n| n.parse::<i64>().ok());
    let (y, m, d) = (date.next()??, date.next()??, date.next()??);
    let rest = said.get(10..)?;
    let clock = match rest.strip_prefix(['T', 't', ' ']) {
        Some(clock) => clock,
        None if rest.is_empty() => "00:00",
        None => return None,
    };
    let (clock, zone) = match clock.find(['Z', 'z', '+', '-']) {
        Some(at) => (clock.get(..at)?, offset(clock.get(at..)?)?),
        None => (clock, zone),
    };
    let mut parts = clock.splitn(3, ':');
    let (h, min): (i64, i64) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let sec = times(parts.next().unwrap_or("0"), SECOND)?;
    let there = (1..=12).contains(&m) && (1..=31).contains(&d) && (1970..2262).contains(&y);
    if !there
        || !(0..24).contains(&h)
        || !(0..60).contains(&min)
        || !(0..=60 * SECOND).contains(&sec)
    {
        return None;
    }
    let whole = days(y, m, d) * 86_400 + h * 3600 + min * 60 - zone;
    whole.checked_mul(SECOND)?.checked_add(sec)
}

/// `Z`, `+02:00` or `-0530`, in seconds.
fn offset(said: &str) -> Option<i64> {
    if said.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let sign = if said.starts_with('-') { -1 } else { 1 };
    let digits: String = said.get(1..)?.chars().filter(|c| *c != ':').collect();
    if digits.len() != 4 {
        return None;
    }
    let (h, m): (i64, i64) = (
        digits.get(..2)?.parse().ok()?,
        digits.get(2..)?.parse().ok()?,
    );
    Some(sign * (h * 3600 + m * 60))
}

/// The days from 1970-01-01 to a date (Howard Hinnant's `days_from_civil`, for years from 0 on).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y / 400, y % 400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The lines written since a moment, out of a log whose every line begins with its time.
#[derive(Debug)]
pub(crate) struct Since {
    from: Moment,
    /// The person asked for the times too.
    stamped: bool,
    out: Vec<u8>,
    err: Vec<u8>,
}

impl Since {
    pub(super) fn new(from: Moment, stamped: bool) -> Since {
        Since {
            from,
            stamped,
            out: Vec::new(),
            err: Vec::new(),
        }
    }

    /// Takes the next bytes of a stream; the lines of it that are whole and new enough.
    pub(super) fn feed(&mut self, which: u8, bytes: &[u8]) -> Vec<u8> {
        let held = match which {
            2 => &mut self.err,
            _ => &mut self.out,
        };
        held.extend_from_slice(bytes);
        let whole = held
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1);
        let lines: Vec<u8> = held.drain(..whole).collect();
        let mut kept = Vec::new();
        for line in lines.split_inclusive(|b| *b == b'\n') {
            kept.extend_from_slice(self.judged(line));
        }
        kept
    }

    /// What is left of a stream that ended without a new line.
    pub(super) fn rest(&mut self) -> [(u8, Vec<u8>); 2] {
        let (out, err) = (std::mem::take(&mut self.out), std::mem::take(&mut self.err));
        [
            (1, self.judged(&out).to_vec()),
            (2, self.judged(&err).to_vec()),
        ]
    }

    /// `line` as it is to be written, nothing for one that is older. One with no time is not a line of the log.
    fn judged<'a>(&self, line: &'a [u8]) -> &'a [u8] {
        let Some(space) = line.iter().position(|b| *b == b' ') else {
            return line;
        };
        let (stamp, text) = line.split_at(space);
        let at = std::str::from_utf8(stamp).ok().and_then(|s| time(s, 0));
        match at {
            Some(at) if at < self.from => &[],
            Some(_) if !self.stamped => text.get(1..).unwrap_or_default(),
            _ => line,
        }
    }
}

/// How long ago a person may mean, for the refusal's example.
pub(super) fn example(now_ms: u64) -> String {
    let hour = u64::try_from(Duration::from_secs(3600).as_millis()).unwrap_or(0);
    rfc3339(now_ms.saturating_sub(hour))
}

#[cfg(test)]
#[path = "since_tests.rs"]
mod tests;
