//! A running unit's report of what is wrong with its instance (protocol minor 6): recorded only while that unit is the
//! one running, journalled as each condition is raised or cleared. Nothing else is decided from it: no restart, no
//! sleep, no wake, no hold.

use super::{Effect, Machine};
use crate::events::{Event, Kind};
use crate::lifecycle::Change;
use doze_module_proto::msg::health::Condition;

impl Machine {
    /// Adds `more`, which begins with `starts`, to the words that say why `name` failed, in the place of what was added so
    /// before; `None`: only that is taken away. Nothing when it did not fail.
    pub(crate) fn failed_besides(&mut self, name: &str, starts: &str, more: Option<&str>) {
        self.table.failed_besides(name, starts, more);
    }

    /// Process `from` of unit `generation` of `name` reports `set`. A report from a unit that is no longer the one
    /// running (stopped, crashed, started again) is nothing: a late frame never brings back what its process took
    /// with it. The journal effects of what changed.
    pub fn report(
        &mut self,
        name: &str,
        generation: u64,
        from: &str,
        set: Vec<Condition>,
    ) -> Vec<Effect> {
        let current = self
            .ctl
            .get(name)
            .and_then(|c| c.unit.as_ref())
            .is_some_and(|u| u.0 == generation);
        if !current {
            return Vec::new();
        }
        self.table
            .set_conditions(name, from, set)
            .iter()
            .map(|c: &Change| Effect::Journal(Event::new(Kind::Health, name).detail(c.detail())))
            .collect()
    }
}
