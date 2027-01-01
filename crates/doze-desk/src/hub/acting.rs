//! What this app is doing to a stack, as the hub tells the pages: while an action of the app is in flight (up, down,
//! restart, a wake that starts the stack), the daemon starting or exiting under it is the action's own doing, so its
//! connection dropping is not a daemon that stopped answering ([`crate::StackView::daemon_lost`]).

use super::Hub;
use crate::changed::{Changed, Parts};
use crate::stack::lock;
use crate::still_runs::StillRuns;
use doze_projects::StackKey;

impl Hub {
    /// Says an action of this app on the stack `key` began (`on`) or ended. When it ends, a loss is counted from
    /// then ([`crate::Link::settle`]), and a stack whose connection is not live is followed afresh: the daemon the
    /// action started is dialled now, at Connecting, not at the follower's next retry after the last one's Down.
    pub fn set_acting(&self, key: &StackKey, on: bool) {
        let mut inner = lock(&self.shared.inner);
        if on {
            // It is asked anew; how that ends is said then.
            inner.still_runs.remove(key);
        }
        let changed = if on {
            inner.acting.insert(key.clone())
        } else {
            inner.acting.remove(key)
        };
        if !on && let Some(s) = inner.stacks.get(key) {
            let now = self.shared.o.clock.now();
            let live = s.with_state(|st| {
                st.view.link.settle(now);
                st.view.link.is_live()
            });
            if !live {
                let pid = s.pid;
                let mut fresh = self.spawn(&inner, key, &key.socket());
                fresh.pid = pid;
                inner.stacks.insert(key.clone(), fresh);
            }
        }
        drop(inner);
        if changed {
            self.changed(Changed::stack(key, Parts::CONN));
        }
    }

    /// A stop of the stack `key` did not end well: something of it may still run, though its daemon has gone. So it is not
    /// shown as stopped until the next action on it, until it is seen to run again, or until
    /// [`Hub::forget_still_runs`]. `known` is what doze says of each block.
    pub fn set_still_runs(&self, key: &StackKey, known: StillRuns) {
        let known = std::sync::Arc::new(known);
        let was = lock(&self.shared.inner)
            .still_runs
            .insert(key.clone(), std::sync::Arc::clone(&known));
        if was != Some(known) {
            self.changed(Changed::stack(key, Parts::CONN));
        }
    }

    /// Nothing is left of the stack `key` that its last stop left running.
    pub fn forget_still_runs(&self, key: &StackKey) {
        if lock(&self.shared.inner).still_runs.remove(key).is_some() {
            self.changed(Changed::stack(key, Parts::CONN));
        }
    }

    /// Whether an action of this app is in flight on the stack `key`.
    pub fn acting(&self, key: &StackKey) -> bool {
        lock(&self.shared.inner).acting.contains(key)
    }
}
