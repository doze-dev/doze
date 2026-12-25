//! How many containers there are, by the list head's filters: the engine's, and the ones stacks share, each once. A
//! shared one is counted by what doze's daemon for them says of it, so one that the engine does not hold (it failed, or
//! is not available) is counted too. The list's head and its filters, the side list, the status line and Home all say
//! this, so no two of them disagree, and each says as many as the list has rows.

use doze_containers_client::control::ContainerView;
use doze_containers_view::list::{self, Status};
use doze_containers_view::verbs::stack_of;

use super::state::EngineState;

/// A shared container, as far as it is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    /// The filter it counts under; `None`: nobody knows its state, so All alone has it.
    pub status: Option<Status>,
    /// The memory it holds now.
    pub held: u64,
}

/// The counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Census {
    /// Every container.
    pub all: usize,
    by: Vec<(Status, usize)>,
    held: u64,
}

/// Whether `c` runs one that stacks share, which its group's row says.
fn is_shared(c: &ContainerView) -> bool {
    stack_of(c).is_some_and(|(stack, _)| stack == doze_projects::shared::NAME)
}

impl Census {
    #[must_use]
    pub fn of(e: &EngineState) -> Census {
        // With none known, what the engine still holds of them has rows of its own.
        let engines: Vec<ContainerView> = e
            .containers
            .iter()
            .filter(|c| e.shared.is_empty() || !is_shared(c))
            .cloned()
            .collect();
        let theirs = |s: Status| e.shared.iter().filter(|c| c.status == Some(s)).count();
        let engines_by = list::statuses(&engines);
        let own = |s: Status| engines_by.iter().find(|(x, _)| *x == s).map_or(0, |x| x.1);
        Census {
            all: engines.len() + e.shared.len(),
            by: Status::ALL
                .into_iter()
                .map(|s| (s, own(s) + theirs(s)))
                .filter(|(_, n)| *n > 0)
                .collect(),
            held: list::held_now(&engines) + e.shared.iter().map(|c| c.held).sum::<u64>(),
        }
    }

    /// How many count under each filter, those with none left out.
    #[must_use]
    pub fn statuses(&self) -> &[(Status, usize)] {
        &self.by
    }

    /// `3 awake`, `1 asleep`, `1 stopped`, and `1 unknown` for those that count under no filter.
    #[must_use]
    pub fn counts(&self) -> Vec<String> {
        let mut out = list::counts_said(&self.by);
        let known: usize = self.by.iter().map(|(_, n)| n).sum();
        if self.all > known {
            let word = doze_display::Look::Unknown.word();
            out.push(format!("{} {word}", self.all - known));
        }
        out
    }

    /// The list's head: the counts, then what the awake ones hold.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = self.counts();
        if self.held > 0 {
            parts.push(doze_containers_view::format::held(self.held));
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::containers::fixtures::day;

    /// Each shared one counts once, by its own state, whether the engine holds it or not.
    #[test]
    fn the_shared_ones_are_counted_too() {
        let mut e = day();
        let before = Census::of(&e);
        assert_eq!(before.all, e.containers.len());
        assert_eq!(before.summary(), list::summary(&e.containers).plain());
        let one = |status, held| Counted { status, held };
        e.shared = vec![
            one(Some(Status::Awake), 1 << 20),
            one(Some(Status::Failed), 0),
            one(None, 0),
        ];
        // The engine's own of the awake one: said by its shared row.
        let mut held = e.containers.first().unwrap().clone();
        held.name = "shared-postgres-18".into();
        held.owner = doze_containers_client::control::Owner::DozeStack {
            stack: doze_projects::shared::NAME.into(),
            block: Some("postgres-18".into()),
        };
        assert!(is_shared(&held));
        e.containers.push(held);
        let now = Census::of(&e);
        assert_eq!(now.all, before.all + 3);
        let n = |c: &Census, s| c.by.iter().find(|x| x.0 == s).map_or(0, |x| x.1);
        for (s, more) in [(Status::Awake, 1), (Status::Failed, 1), (Status::Asleep, 0)] {
            assert_eq!(n(&now, s), n(&before, s) + more, "{s:?}");
        }
        assert!(now.counts().contains(&"1 unknown".to_owned()));
    }
}
