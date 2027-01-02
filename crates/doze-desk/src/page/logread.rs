//! What a logs page reads from its [`LogIndex`]: the rows in view, the counts, the hits.

use super::logindex::{EVENT, HIT, LogIndex, NUMBER, nanos};
use super::logs::{self, Line};
use super::time::Zone;
use crate::ring::LogRing;
use std::ops::Range;
use std::time::SystemTime;

/// Which line, or which of doze's events, a row shows. A row's place changes as lines come and go, and with the filter;
/// this does not. Made of its time, whether it is an event, and its number in the ring or the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineName(i64, bool, u64);

impl LogIndex {
    /// How many lines are shown.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Each level's count, over every line of the page (shown or not).
    pub fn counts(&self) -> [usize; 4] {
        self.counts
    }

    /// How many lines the filter matched, over every level.
    pub fn matches(&self) -> usize {
        self.matches
    }

    /// The run numbers seen, oldest first.
    pub fn runs(&self) -> Vec<u32> {
        self.runs.iter().copied().collect()
    }

    /// The instances with lines, in the order they first appear: each gets the same colour every time.
    pub fn instances(&self) -> &[String] {
        &self.instances
    }

    /// Which of the six instance colours `inst` is drawn in.
    pub fn hue(&self, inst: &str) -> usize {
        self.instances.iter().position(|i| i == inst).unwrap_or(0) % 6
    }

    /// The rows `range` of the list, as drawn.
    pub fn rows(
        &self,
        ring: &LogRing,
        range: Range<usize>,
        now: SystemTime,
        zone: Zone,
    ) -> Vec<Line> {
        let merged = self.query.merged();
        let n = self.len();
        self.entries
            .range(range.start.min(n)..range.end.min(n))
            .map(|&e| {
                let i = e & NUMBER;
                if e & EVENT != 0 {
                    usize::try_from(i)
                        .ok()
                        .and_then(|i| self.events.get(i))
                        .map(|d| logs::event_line(d, now, zone))
                        .unwrap_or_default()
                } else {
                    ring.at(i)
                        .map(|l| logs::line_of(&l, merged, now, zone))
                        .unwrap_or_default()
                }
            })
            .collect()
    }

    /// Whether row `row` is a hit (find mode).
    pub fn is_hit(&self, row: usize) -> bool {
        self.entries.get(row).is_some_and(|&e| e & HIT != 0)
    }

    /// How many hits there are.
    pub fn hit_count(&self) -> usize {
        self.hit_n
    }

    /// The hit after row `from` (`back`: before it), wrapping; and its place among the hits, from 0.
    pub fn next_hit(&self, from: Option<usize>, back: bool) -> Option<(usize, usize)> {
        let hits: Vec<usize> = (0..self.len()).filter(|&r| self.is_hit(r)).collect();
        let n = hits.len();
        if n == 0 {
            return None;
        }
        let at = match (from, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(f), false) => hits.iter().position(|&h| h > f).unwrap_or(0),
            (Some(f), true) => hits.iter().rposition(|&h| h < f).unwrap_or(n - 1),
        };
        hits.get(at).map(|&row| (row, at))
    }

    /// Which line row `row` shows.
    pub fn name(&self, ring: &LogRing, row: usize) -> Option<LineName> {
        self.name_of(ring, *self.entries.get(row)?)
    }

    fn name_of(&self, ring: &LogRing, e: u64) -> Option<LineName> {
        let n = e & NUMBER;
        if e & EVENT != 0 {
            let event = self.events.get(usize::try_from(n).ok()?)?;
            return Some(LineName(nanos(event.time), true, event.seq));
        }
        Some(LineName(nanos(ring.at(n)?.time), false, n))
    }

    /// The row of a line, while it is shown.
    fn row_of(&self, LineName(time, event, n): LineName) -> Option<usize> {
        let entry = if event {
            let is = |e: &super::logs::DozeLine| e.seq == n && nanos(e.time) == time;
            EVENT | self.events.iter().rposition(is)? as u64
        } else {
            n
        };
        self.entries.iter().position(|&e| e & !HIT == entry)
    }

    /// The rows from one line to another, whichever comes first. Where one is not shown (any more), from or to the
    /// nearest line between them; none if there is none.
    pub fn span(&self, ring: &LogRing, (a, b): (LineName, LineName)) -> Option<Range<usize>> {
        // One instance's lines are in the ring's order, the merged ones in their times'.
        let at = |n: LineName| {
            if self.query.merged() {
                n
            } else {
                LineName(0, n.1, n.2)
            }
        };
        let (a, b) = if at(a) <= at(b) { (a, b) } else { (b, a) };
        let is =
            |e: u64, f: &dyn Fn(LineName) -> bool| self.name_of(ring, e).is_some_and(|n| f(at(n)));
        let first = self
            .row_of(a)
            .or_else(|| self.entries.iter().position(|&e| is(e, &|n| n > at(a))))?;
        let last = self
            .row_of(b)
            .or_else(|| self.entries.iter().rposition(|&e| is(e, &|n| n < at(b))))?;
        (first <= last).then_some(first..last + 1)
    }

    /// The row of a hit, and its place among the hits, from 0; none once it is not shown.
    pub fn hit_at(&self, name: LineName) -> Option<(usize, usize)> {
        let row = self.row_of(name)?;
        let before = self.entries.range(..row).filter(|&&e| e & HIT != 0);
        Some((row, before.count()))
    }
}
