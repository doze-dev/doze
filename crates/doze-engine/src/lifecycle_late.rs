//! An instance that runs and was not ready in its time. It is late, not failed: it may be a database half-way through its
//! first start, and what is stopped there comes up the next time with half of its data. So it is left to run, it is not
//! put to sleep for being idle while it may be setting itself up, and it says what was missing until it is ready.

use super::{Now, Slot, State, Table};
use std::time::{Duration, Instant};

/// How long from its start one that is late is left alone by the idle rule: long enough for a large seed, and an end to
/// it, so that one that never gets ready does not keep its machine awake for good. The containers engine gives the
/// same.
pub const SETTING_UP: Duration = Duration::from_secs(3600);

impl Table {
    /// It runs and is not ready in its time: `why` says what was missing.
    pub fn mark_late(&mut self, name: &str, why: &str) {
        let s = self.slot(name);
        s.late = Some(why.to_string());
        s.view.last_error = why.to_string();
    }

    /// What was missing, while it runs and is late.
    pub fn late(&self, name: &str) -> Option<&str> {
        self.slots.get(name).and_then(|s| s.late.as_deref())
    }

    /// One that was late is ready after all: its idle time starts now. `false` when it was not late.
    pub fn late_ready(&mut self, name: &str, now: Now) -> bool {
        if self.late(name).is_none() {
            return false;
        }
        let s = self.slot(name);
        s.late = None;
        s.view.last_error.clear();
        if s.view.state == State::Idle {
            s.idle_since = Some(now.mono);
        }
        true
    }
}

/// `at`, or later while `s` is late.
pub(super) fn held(s: &Slot, at: Instant) -> Option<Instant> {
    match (&s.late, s.started) {
        (Some(_), Some(started)) => Some(at.max(started.checked_add(SETTING_UP)?)),
        _ => Some(at),
    }
}
