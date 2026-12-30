//! What a stack uses and does not run: a container that several projects share, which another daemon runs. The engine asks for it before it starts what needs it, and keeps nothing of it. It has no state here, so no view shows
//! one, no pid of it is recorded, nothing holds it awake, and no verb of this stack stops it.

use crate::Endpoint;
use crate::engine::Engine;
use crate::error::{Error, Wanting};
use crate::stack::{BoxFuture, Kind, Service, Stack, When};
use crate::tasks::needing;
use std::fmt::Debug;
use std::sync::Arc;

/// It is ready: both facts in one answer, so that they are of one moment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ready {
    pub endpoint: Endpoint,
    /// Which data it has ([`Outside::data`]).
    pub data: String,
    /// What it is at work on still, as [`crate::ready::Readiness::at_work`]: what needs it asks again until this is empty.
    pub at_work: Option<String>,
}

/// Why it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unready {
    pub why: String,
    /// As in [`Wanting::lasts`].
    pub lasts: bool,
}

impl Unready {
    /// As the failure of a start that needs `need`, said in `words`.
    pub(crate) fn fails(self, need: &str, words: impl FnOnce(&str) -> String) -> Error {
        Error::Outside(Wanting {
            need: need.to_owned(),
            why: words(&self.why),
            lasts: self.lasts,
        })
    }
}

/// Something a stack uses and does not run.
pub trait Outside: Send + Sync + Debug {
    /// It is there and awake: where it is reached, and which data it has. Asked before each start of what needs it, and
    /// dropped when that start is cancelled. It bounds itself; its failure is the start's.
    fn ready(&self) -> BoxFuture<'_, Result<Ready, Unready>>;

    /// Which data this stack has in it, as far as is known without waking it: empty when it is not known, and another
    /// word than before once the data was deleted. A task that ran against other data runs again.
    fn data(&self) -> BoxFuture<'_, Result<String, String>>;

    /// Where it is reached, said without waking it.
    fn endpoint(&self) -> Endpoint;

    /// Why a verb of this stack does nothing to it, in one sentence that says what does.
    fn not_ours(&self) -> String;
}

impl Service {
    /// Something this stack uses and does not run.
    pub fn outside(name: &str, outside: Arc<dyn Outside>) -> Service {
        Service::of(name, Kind::Outside(outside))
    }

    pub(crate) fn as_outside(&self) -> Option<&Arc<dyn Outside>> {
        match &self.kind {
            Kind::Outside(o) => Some(o),
            _ => None,
        }
    }
}

impl Stack {
    /// The services this stack runs: the ones that have a state.
    pub fn run_here(&self) -> impl Iterator<Item = &Service> {
        self.services.iter().filter(|s| s.as_outside().is_none())
    }

    /// Whose data the task `task` runs against, of what this stack does not run: what it needs, itself or through other
    /// tasks. The same rule as a reset's ([`crate::tasks::needing`]), but for a need of its own that it does not wait for:
    /// that one is not woken to be asked.
    pub(crate) fn outside_of(&self, task: &Service) -> Vec<(&str, &Arc<dyn Outside>)> {
        let lazy = |n: &str| {
            let mut its = task.needs.iter().filter(|need| need.name == n);
            its.any(|need| need.when == When::Lazy)
        };
        let all = self.services.iter();
        all.filter_map(|s| Some((s.name.as_str(), s.as_outside()?)))
            .filter(|(n, _)| needing(&self.nodes, n).contains(&task.name) && !lazy(n))
            .collect()
    }

    /// What a start of `name` waits for, itself or through others, each after what it needs itself; and what it needs of
    /// what this stack does not run without waiting for it.
    pub fn leans_on(&self, name: &str) -> Vec<String> {
        let mut found = Vec::new();
        self.lean(name, &mut std::collections::BTreeSet::new(), &mut found);
        found
    }

    fn lean(
        &self,
        name: &str,
        seen: &mut std::collections::BTreeSet<String>,
        found: &mut Vec<String>,
    ) {
        for need in self.service(name).iter().flat_map(|s| &s.needs) {
            let outside = |s: &Service| s.as_outside().is_some();
            let waited = need.when != When::Lazy || self.service(&need.name).is_some_and(outside);
            if waited && need.name != name && seen.insert(need.name.clone()) {
                self.lean(&need.name, seen, found);
                found.push(need.name.clone());
            }
        }
    }

    /// What works on the data of `name`: what needs it, and what needs a task that does. In declaration order.
    pub fn users_of(&self, name: &str) -> Vec<String> {
        let mut on = std::collections::BTreeSet::from([name]);
        let mut users = std::collections::BTreeSet::new();
        // Each round adds one at least, or is the last.
        for _ in &self.services {
            let needs = |s: &&Service| s.needs.iter().any(|n| on.contains(n.name.as_str()));
            let more: Vec<&Service> = self.services.iter().filter(needs).collect();
            let tasks = more.iter().filter(|s| matches!(s.kind, Kind::Task(_)));
            on.extend(tasks.map(|s| s.name.as_str()));
            let before = users.len();
            users.extend(more.iter().map(|s| s.name.as_str()));
            if users.len() == before {
                break;
            }
        }
        let all = self.services.iter().map(|s| &s.name);
        all.filter(|n| users.contains(n.as_str()))
            .cloned()
            .collect()
    }
}

impl Engine {
    /// `name` when it is something this stack uses and does not run.
    pub(crate) fn outside(&self, name: &str) -> Option<Arc<dyn Outside>> {
        self.stack().service(name)?.as_outside().cloned()
    }

    /// Refuses what only the stack that runs `name` can do to it.
    pub(crate) fn ours(&self, name: &str) -> Result<(), Error> {
        match self.outside(name) {
            Some(o) => Err(Error::Failed(o.not_ours())),
            None => Ok(()),
        }
    }
}
