//! The journal a stack keeps: the last events, oldest first, each once. The pages ask for them in the words' types
//! on every refresh, so each is read into those once and kept ([`Journal::said`]): a time is text on the wire.

use std::ops::{Deref, DerefMut};
use std::sync::OnceLock;

use doze_control::Event;

use crate::convert;

/// How many journal events a stack keeps, as the Go dash and hub did.
pub const EVENTS_KEPT: usize = 300;

/// The events as the daemon sent them, and the same in the words' types once something has asked for them.
#[derive(Debug, Clone, Default)]
pub struct Journal {
    kept: Vec<Event>,
    said: OnceLock<Vec<doze_display::Event>>,
}

impl Journal {
    /// The events in the words' types, in step with the kept ones.
    pub fn said(&self) -> &[doze_display::Event] {
        self.said
            .get_or_init(|| self.kept.iter().map(convert::event).collect())
    }

    /// Adds `e` unless it is already there, keeping the last [`EVENTS_KEPT`]. Returns whether it was added.
    pub(crate) fn add(&mut self, e: &Event) -> bool {
        if seen(&self.kept, e) {
            return false;
        }
        self.kept.push(e.clone());
        let extra = self.kept.len().saturating_sub(EVENTS_KEPT);
        self.kept.drain(..extra);
        // What was read stays read: only the new one is.
        if let Some(said) = self.said.get_mut() {
            said.push(convert::event(e));
            said.drain(..extra.min(said.len()));
        }
        true
    }
}

impl From<Vec<Event>> for Journal {
    fn from(kept: Vec<Event>) -> Journal {
        Journal {
            kept,
            said: OnceLock::new(),
        }
    }
}

impl PartialEq for Journal {
    fn eq(&self, other: &Journal) -> bool {
        self.kept == other.kept
    }
}

impl Deref for Journal {
    type Target = Vec<Event>;

    fn deref(&self) -> &Vec<Event> {
        &self.kept
    }
}

/// A change made by hand forgets what was read, so it cannot go stale.
impl DerefMut for Journal {
    fn deref_mut(&mut self) -> &mut Vec<Event> {
        self.said = OnceLock::new();
        &mut self.kept
    }
}

/// Whether the journal already holds `e`: a daemon replays its journal on a resubscribe from the start (or a
/// scripted one with no sequence numbers does), and a page must not read an event twice. Numbered events are the
/// same when their numbers are; others when their time, kind, instance and detail are.
fn seen(events: &[Event], e: &Event) -> bool {
    events.iter().rev().any(|h| {
        if e.seq > 0 && h.seq > 0 {
            return h.seq == e.seq;
        }
        h.time.unix_nanos() == e.time.unix_nanos()
            && h.kind == e.kind
            && h.instance == e.instance
            && h.detail == e.detail
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn event(seq: u64) -> Event {
        serde_json::from_value(serde_json::json!({
            "seq": seq, "time": "2026-11-13T04:19:47Z", "kind": "wake", "instance": format!("i{seq}")
        }))
        .unwrap()
    }

    #[test]
    fn what_was_read_stays_in_step_with_what_is_kept() {
        let mut j = Journal::default();
        assert!(j.add(&event(1)));
        assert_eq!(j.said().len(), 1);
        for seq in 2..=EVENTS_KEPT as u64 + 5 {
            assert!(j.add(&event(seq)));
        }
        assert!(!j.add(&event(7)), "each once");
        let names =
            |j: &Journal| -> Vec<String> { j.said().iter().map(|e| e.instance.clone()).collect() };
        let kept: Vec<String> = j.iter().map(|e| e.instance.clone()).collect();
        assert_eq!((names(&j).len(), names(&j)), (EVENTS_KEPT, kept));
        // A change by hand is read again.
        j.truncate(1);
        assert_eq!(names(&j), ["i6"]);
    }
}
