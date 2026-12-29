//! A Compose project's row acts on the project: it says how many of its members are awake (`2 of 3 awake`) and
//! offers Start all, Stop all, and a ⋯ with Restart all and Remove project. Start all starts only the stopped
//! members, each after what it waits for (`doze_containers_view::compose`); Stop all stops only those that are not
//! stopped, dependants first. Each is the engine's per-container asks, one after another. A doze stack's group has
//! none of this: its tab and its daemon own it.

use doze_containers_view::Container;
use doze_containers_view::compose;
use doze_containers_view::container::GroupKind;
use serde::Serialize;

use super::state::EngineState;
use crate::act::Busy;

/// Start all's label.
pub const START_ALL: &str = "Start all";
/// Stop all's label.
pub const STOP_ALL: &str = "Stop all";
/// The ⋯'s Restart all, and what it does.
pub const RESTART_ALL: (&str, &str) = ("Restart all", "stops each, then starts them in order");
/// The ⋯'s Remove project, and what it does.
pub const REMOVE_PROJECT: (&str, &str) = (
    "Remove project",
    "with a moment to undo; volumes and images stay",
);

/// A Compose project, as its group's head shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    /// Its name.
    pub name: String,
    /// `2 of 3 awake`: every member counted, shown in the list or not.
    pub awake: String,
    /// What Start all starts, in order.
    pub start: Vec<String>,
    /// What Stop all stops, in order.
    pub stop: Vec<String>,
    /// Every member, in start order: what Remove project removes.
    pub members: Vec<String>,
    /// The engine does not answer, so nothing is asked of it: why its buttons do nothing.
    #[serde(skip)]
    pub silent: bool,
    /// A button of the project pressed and not yet shown done (`super::pending`).
    #[serde(skip)]
    pub busy: Option<Busy>,
}

impl Project {
    /// What its head says in place of the buttons while one is under way: `Stopping…`.
    #[must_use]
    pub fn doing(&self) -> Option<&'static str> {
        self.busy.map(Busy::label)
    }
}

/// The key a group is kept by (folded or not, pressed or not): `compose/blog`, `stack/market`, `own`.
#[must_use]
pub fn key(kind: &GroupKind) -> String {
    match kind {
        GroupKind::Compose(n) => format!("compose/{n}"),
        GroupKind::Stack(n) => format!("stack/{n}"),
        GroupKind::OnTheirOwn => "own".to_owned(),
    }
}

/// Every member of the Compose project `name`, as the engine lists them.
#[must_use]
pub fn members<'a>(e: &'a EngineState, name: &str) -> Vec<&'a Container> {
    e.containers
        .iter()
        .filter(|c| matches!(GroupKind::of(c), GroupKind::Compose(p) if p == name))
        .collect()
}

/// The project `name` as its head shows it; nothing when the engine lists none of its members.
#[must_use]
pub fn of(e: &EngineState, name: &str) -> Option<Project> {
    let m = members(e, name);
    if m.is_empty() {
        return None;
    }
    let names = |cs: Vec<&Container>| cs.into_iter().map(|c| c.name.clone()).collect();
    Some(Project {
        silent: false,
        name: name.to_owned(),
        awake: compose::awake_of(&m),
        start: names(compose::to_start(&m)),
        stop: names(compose::to_stop(&m)),
        members: names(compose::start_order(&m)),
        busy: None,
    })
}

/// One of a project's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectAct {
    StartAll,
    StopAll,
    RestartAll,
}

impl ProjectAct {
    /// Its label: `Start all`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            ProjectAct::StartAll => START_ALL,
            ProjectAct::StopAll => STOP_ALL,
            ProjectAct::RestartAll => RESTART_ALL.0,
        }
    }

    /// What is said when the engine refused `member`'s ask and the run went no further (a member started before
    /// what it waits for would only fail): `Start all stopped at blog-db-1: nothing after it was asked.`
    #[must_use]
    pub fn halted(self, member: &str) -> String {
        format!(
            "{} stopped at {member}: nothing after it was asked.",
            self.label()
        )
    }
}

/// What a project's button asks, in order: the stops, then the starts; and each member pressed with what it is
/// doing meanwhile (a restart's stopped members start).
#[derive(Debug, Clone, PartialEq)]
pub struct Run<'a> {
    pub busy: Busy,
    pub pressed: Vec<(&'a Container, Busy)>,
    pub stop: Vec<String>,
    pub start: Vec<String>,
}

/// What `act` on the project `name` asks.
#[must_use]
pub fn run<'a>(e: &'a EngineState, name: &str, act: ProjectAct) -> Run<'a> {
    let m = members(e, name);
    let names = |cs: &[&Container]| cs.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    let with = |cs: &[&'a Container], b: Busy| cs.iter().map(|c| (*c, b)).collect::<Vec<_>>();
    match act {
        ProjectAct::StartAll => {
            let start = compose::to_start(&m);
            Run {
                busy: Busy::Starting,
                pressed: with(&start, Busy::Starting),
                stop: Vec::new(),
                start: names(&start),
            }
        }
        ProjectAct::StopAll => {
            let stop = compose::to_stop(&m);
            Run {
                busy: Busy::Stopping,
                pressed: with(&stop, Busy::Stopping),
                stop: names(&stop),
                start: Vec::new(),
            }
        }
        ProjectAct::RestartAll => {
            let (stop, all) = (compose::to_stop(&m), compose::start_order(&m));
            let pressed = all
                .iter()
                .map(|c| {
                    let on = stop.iter().any(|s| s.name == c.name);
                    (*c, if on { Busy::Restarting } else { Busy::Starting })
                })
                .collect();
            Run {
                busy: Busy::Restarting,
                pressed,
                stop: names(&stop),
                start: names(&all),
            }
        }
    }
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
