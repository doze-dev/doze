//! An instance that runs and was not ready in its time. It is late, not failed: it may be a database half-way through its
//! first start, and what is stopped there comes up the next time with half of its data. So it is left to run, it is not
//! put to sleep for being idle while it may be setting itself up, and it says what was missing until it is ready.
//!
//! How long that may be is not decided here: who says that it is late says so too ([`Late::setting_up`]), since only
//! they see whether it is at work. For a container that is the containers engine.

use super::{Now, Slot, State, Table};
use crate::ready::Late;

impl Table {
    /// It runs and is not ready in its time: `why` says what was missing. It may be setting itself up until its owner
    /// says otherwise ([`Table::late_said`]).
    pub fn mark_late(&mut self, name: &str, why: &str) {
        let s = self.slot(name);
        s.late = Some(Late {
            why: why.to_string(),
            setting_up: true,
        });
        s.view.last_error = why.to_string();
    }

    /// What is said now of one that is late, by its owner. Its idle time starts when it is no longer setting itself up.
    /// The lines of its log quoted under the reason stay. Nothing for one that is not late, or when it is no news.
    pub fn late_said(&mut self, name: &str, said: &Late, now: Now) {
        let Some(held) = self.slots.get(name).and_then(|s| s.late.as_ref()) else {
            return;
        };
        let quoted = held.why.split_once('\n').map(|(_, lines)| lines);
        let mut why = format!("{name} {}", said.why);
        if let Some(lines) = quoted {
            why.push('\n');
            why.push_str(lines);
        }
        let next = Late {
            why,
            setting_up: said.setting_up,
        };
        if *held == next {
            return;
        }
        let begins = held.setting_up && !next.setting_up;
        let s = self.slot(name);
        s.view.last_error.clone_from(&next.why);
        s.late = Some(next);
        if begins && s.view.state == State::Idle {
            s.idle_since = Some(now.mono);
        }
    }

    /// What was missing, while it runs and is late.
    pub fn late(&self, name: &str) -> Option<&str> {
        let late = self.slots.get(name)?.late.as_ref()?;
        Some(&late.why)
    }

    /// One that was late is ready after all: its idle time starts now. `false` when it was not late.
    pub fn late_ready(&mut self, name: &str, now: Now) -> bool {
        if self.late(name).is_none() {
            return false;
        }
        let s = self.slot(name);
        s.late = None;
        s.ready += 1;
        s.view.last_error.clear();
        if s.view.state == State::Idle {
            s.idle_since = Some(now.mono);
        }
        true
    }
}

/// Whether `s` may still be setting itself up, so that the idle rule leaves it alone.
pub(super) fn held(s: &Slot) -> bool {
    s.late.as_ref().is_some_and(|l| l.setting_up)
}
