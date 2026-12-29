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
    whole.checked_mul(unit)?.checked_add(fraction(part, unit)?)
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
    let there = (1..=12).contains(&m) && (1970..2262).contains(&y) && d >= 1 && d <= last_day(y, m);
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

/// The last day of a month.
fn last_day(y: i64, m: i64) -> i64 {
    let (y, next) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days(y, next, 1) - days(if m == 12 { y - 1 } else { y }, m, 1)
}

/// The days from 1970-01-01 to a date (Howard Hinnant's `days_from_civil`, for years from 0 on).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y / 400, y % 400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The lines written since a moment, out of a log whose every piece begins with its time: a line, or 16 KB of a longer one.
#[derive(Debug)]
pub(crate) struct Since {
    from: Moment,
    /// The person asked for the times too.
    stamped: bool,
    /// What came of a line that is not whole.
    held: Vec<u8>,
}

/// The most of a line that the engine keeps in one piece, as Docker does; each piece of a longer one has a time of its own.
const PIECE: usize = 16 << 10;
/// More than a time takes.
const STAMP: usize = 40;

/// How long the first piece in `held` is, a log's of a container with a terminal, which has no frames; `None`: not all of it
/// is there.
fn whole(held: &[u8]) -> Option<usize> {
    let stamp = stamp(held).map_or(0, |(_, text)| held.len() - text.len());
    let most = if stamp > 0 { stamp + PIECE } else { usize::MAX };
    let line = held.iter().take(most).position(|b| *b == b'\n');
    line.map(|at| at + 1)
        .or_else(|| (held.len() >= most).then_some(most))
}

/// The time at the start of `piece`, and what is after it.
fn stamp(piece: &[u8]) -> Option<(Moment, &[u8])> {
    let space = piece.iter().take(STAMP).position(|b| *b == b' ')?;
    let (stamp, text) = piece.split_at(space);
    let at = time(std::str::from_utf8(stamp).ok()?, 0)?;
    Some((at, text.get(1..).unwrap_or_default()))
}

impl Since {
    pub(super) fn new(from: Moment, stamped: bool) -> Since {
        Since {
            from,
            stamped,
            held: Vec::new(),
        }
    }

    /// Takes the next bytes of a log without frames; what of it is whole and new enough.
    pub(super) fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.held.extend_from_slice(bytes);
        let mut held = std::mem::take(&mut self.held);
        let (mut kept, mut done) = (Vec::new(), 0);
        while let Some(rest) = held.get(done..)
            && let Some(len) = whole(rest)
        {
            kept.extend_from_slice(self.judged(rest.get(..len).unwrap_or_default()));
            done += len;
        }
        held.drain(..done);
        self.held = held;
        kept
    }

    /// What is left of one that ended without a new line.
    pub(super) fn rest(&mut self) -> Vec<u8> {
        let held = std::mem::take(&mut self.held);
        self.judged(&held).to_vec()
    }

    /// A `piece` of the log as it is to be written, nothing for one that is older. One with no time is not the log's.
    pub(super) fn judged<'a>(&self, piece: &'a [u8]) -> &'a [u8] {
        match stamp(piece) {
            Some((at, _)) if at < self.from => &[],
            Some((_, text)) if !self.stamped => text,
            _ => piece,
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
