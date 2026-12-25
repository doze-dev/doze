//! An instance in use in a way this engine does not see and was told of when it wanted to put it to sleep
//! ([`crate::rest`]): it does not sleep, and says what uses it, until that is over.

use super::{Now, Slot, State, Table};

impl Table {
    /// `by` uses it: the idle rule leaves it alone until [`Table::use_over`].
    pub fn mark_used(&mut self, name: &str, by: &str) {
        self.slot(name).used = Some(by.to_string());
    }

    /// What uses it, as it was last told.
    pub fn used(&self, name: &str) -> Option<&str> {
        self.slots.get(name)?.used.as_deref()
    }

    /// That use has ended: its idle time starts now.
    pub fn use_over(&mut self, name: &str, now: Now) {
        let s = self.slot(name);
        s.used = None;
        if s.view.state == State::Idle {
            s.idle_since = Some(now.mono);
        }
    }
}

/// Whether the idle rule leaves `s` alone for it.
pub(super) fn held(s: &Slot) -> bool {
    s.used.is_some()
}
