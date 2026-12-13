//! An instance's conditions: what its running processes say is wrong with it (protocol minor 6). Each process with a
//! health channel sends its whole set; the instance's conditions are every process's, worst first. They are not a
//! state and change none: they go, with no journal line, whenever the process does (a start, a stop, a crash), since
//! an instance that is not running has no health to show.

use super::{Slot, Table};
use doze_module_proto::msg::health::{self, Condition, Level};

/// One condition raised, changed or cleared by a report: what the journal says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// New, or its level or title changed.
    Raised(Condition),
    /// No longer reported.
    Cleared(Condition),
}

impl Change {
    /// The journal's `detail`: `bad: <title>`, `warn: <title>` or `cleared: <title>`.
    pub fn detail(&self) -> String {
        match self {
            Change::Raised(c) => format!("{}: {}", c.severity().as_str(), c.title),
            Change::Cleared(c) => format!("cleared: {}", c.title),
        }
    }
}

impl Table {
    /// Process `from` of `name` reports `set` (already within the limits): the instance's conditions become every
    /// process's. Only while it runs or is starting; a report for an instance with no process is nothing. The same set
    /// again moves no version and changes nothing. Returns what was raised or cleared, for the journal.
    pub fn set_conditions(&mut self, name: &str, from: &str, set: Vec<Condition>) -> Vec<Change> {
        let Some(s) = self.slots.get(name) else {
            return Vec::new();
        };
        let up = s.view.state.running() || s.view.state == crate::state::State::Booting;
        let same = s.reports.get(from).map_or(set.is_empty(), |r| *r == set);
        if !up || same {
            return Vec::new();
        }
        let s = self.slot(name);
        let before = std::mem::take(&mut s.view.conditions);
        if set.is_empty() {
            s.reports.remove(from);
        } else {
            s.reports.insert(from.to_owned(), set);
        }
        s.view.conditions = merged(s);
        changes(&before, &s.view.conditions)
    }

    /// The worst level among `name`'s conditions, if it has any.
    pub fn worst(&self, name: &str) -> Option<Level> {
        self.slots
            .get(name)?
            .view
            .conditions
            .iter()
            .map(Condition::severity)
            .max()
    }
}

/// Every process's conditions, worst first; a condition two processes both report is listed once, the worse kept.
fn merged(s: &Slot) -> Vec<Condition> {
    let mut all: Vec<Condition> = s.reports.values().flatten().cloned().collect();
    health::sort(&mut all);
    let mut out: Vec<Condition> = Vec::with_capacity(all.len());
    for c in all {
        if !out.iter().any(|k| k.id == c.id) {
            out.push(c);
        }
    }
    out
}

/// What moved from `before` to `after`, by id: raised when new or its level or title changed, cleared when gone.
fn changes(before: &[Condition], after: &[Condition]) -> Vec<Change> {
    let mut out = Vec::new();
    for c in after {
        let was = before.iter().find(|b| b.id == c.id);
        if was.is_none_or(|b| b.severity() != c.severity() || b.title != c.title) {
            out.push(Change::Raised(c.clone()));
        }
    }
    for b in before {
        if !after.iter().any(|c| c.id == b.id) {
            out.push(Change::Cleared(b.clone()));
        }
    }
    out
}

/// The process went: every report with it.
pub(super) fn clear(s: &mut Slot) {
    s.reports.clear();
    s.view.conditions.clear();
}
