//! A crash that doze mended by starting the program again: the run that is on now is well and says nothing of it, and what
//! went wrong is in the log of the run before. `doze logs` ends with where that is, and `doze status` has it in the note.
//! The journal has the fact, as for `doze why`.

use crate::stack::Stack;
use doze_control::Timestamp;
use doze_journal::{CRASH, Event, FAILED, SLEEP};
use doze_order::Keyed;
use serde::Serialize;
use std::collections::BTreeMap;

/// A run that crashed, right before the newest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Crashed {
    pub(crate) instance: String,
    /// When, on this machine's clock.
    pub(crate) at: String,
}

impl Crashed {
    fn where_(&self) -> String {
        format!("doze logs {} --run -1", self.instance)
    }

    /// The line under its log.
    pub(crate) fn line(&self) -> String {
        format!("the run before crashed at {}: {}", self.at, self.where_())
    }

    /// The end of its note.
    pub(crate) fn note(&self) -> String {
        format!("crashed at {}: {}", self.at, self.where_())
    }
}

/// Of each of `names` whose newest run began because the one before it crashed, that crash.
pub(crate) fn before(stack: &Stack, names: &[String], zone: &jiff::tz::TimeZone) -> Vec<Crashed> {
    let all = doze_journal::read(&stack.key.journal()).unwrap_or_default();
    let of: BTreeMap<&str, Vec<&Event>> = names
        .iter()
        .map(|n| {
            (
                n.as_str(),
                all.iter().filter(|e| e.instance == *n).collect(),
            )
        })
        .keyed();
    let each = names.iter().filter_map(|n| {
        let at = last(of.get(n.as_str())?)?.time?;
        Some(Crashed {
            instance: n.clone(),
            at: crate::clock::wall(&Timestamp::from_system_time(at.into()), zone),
        })
    });
    each.collect()
}

/// The crash that ended the run before the newest, of one instance's events, oldest first. After it nothing but the start
/// that followed: a sleep or a start that failed is a run of its own, and one that crashed and was not started since is
/// the newest itself.
fn last<'e>(events: &[&'e Event]) -> Option<&'e Event> {
    let mut started = false;
    for e in events.iter().rev() {
        match e.kind.as_str() {
            CRASH => return started.then_some(*e),
            SLEEP | FAILED => return None,
            doze_journal::READY => started = true,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_crash_right_before_the_newest_run_is_told() {
        // What happened, and the index of the crash that is told.
        for (kinds, want) in [
            ("wake ready crash restart wake ready", Some(2)),
            ("wake ready crash restart ready", Some(2)),
            (
                "wake ready crash restart ready crash restart ready",
                Some(5),
            ),
            ("wake ready crash give_up wake ready", Some(2)),
            // Not started again yet, or not up again: status says it is crashing.
            ("wake ready crash", None),
            ("wake ready crash restart", None),
            // It slept since, or ran well since.
            ("wake ready crash restart ready sleep wake ready", None),
            ("wake ready crash wake failed", None),
            ("wake ready", None),
            ("", None),
        ] {
            let events: Vec<Event> = kinds
                .split_whitespace()
                .map(|k| Event {
                    kind: k.into(),
                    ..Event::default()
                })
                .collect();
            let all: Vec<&Event> = events.iter().collect();
            let told = last(&all).and_then(|c| all.iter().position(|e| std::ptr::eq(*e, c)));
            assert_eq!(told, want, "{kinds}");
        }
    }
}
