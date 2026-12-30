//! An instance that goes on working with nobody connected ([`crate::work`]). It did so in all of its idle time, so that
//! starts over, and it says so until somebody connects, or an idle time passes without work and it sleeps.

use super::{Now, Slot, State, Table};
use std::time::{Duration, Instant};

/// What is known of its work.
#[derive(Debug, Clone)]
pub(super) struct Work {
    /// What it does, as its row says it.
    by: String,
    /// When nobody used it any more.
    since: Instant,
}

impl Table {
    /// It worked, as `by` says, in the idle time that is over at `now`: another begins. How long it has gone on by now.
    pub fn mark_working(&mut self, name: &str, by: &str, now: Now) -> Duration {
        let s = self.slot(name);
        let since = s.work.as_ref().map(|w| w.since).or(s.idle_since);
        let since = since.unwrap_or(now.mono);
        s.work = Some(Work {
            by: by.to_owned(),
            since,
        });
        s.idle_since = Some(now.mono);
        now.mono.saturating_duration_since(since)
    }

    /// What it was working at when its last idle time was over.
    pub fn working(&self, name: &str) -> Option<&str> {
        let s = self.slots.get(name)?;
        let idle = s.view.state == State::Idle;
        s.work.as_ref().filter(|_| idle).map(|w| w.by.as_str())
    }
}

/// Somebody uses it, or it has ended.
pub(super) fn over(s: &mut Slot) {
    s.work = None;
}
