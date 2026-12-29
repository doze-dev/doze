//! The daemon's picture of each container block, held to the engine's. The daemon owns a stack container's wake
//! and sleep: awake in the stack is its `doze __container` process running. The engine can still change the
//! container without it: a connection to the port it publishes the container on wakes a sleeper (the engine keeps
//! listening while it sleeps), another client may start it, an engine that restarts keeps a running VM and its
//! containers while the process lost its connection, and a process killed outright puts nothing to sleep. So the
//! daemon never trusts its own picture alone: it follows the engine's events (and looks at every container when it
//! connects), and after a sleep or an off it looks again ([`after`]), so the verb is what the engine then says.
//!
//! While it runs ([`reconcile`]): the stack's state of the instance against what the engine has the container doing.
//!
//! | The instance                       | The engine: awake      | asleep                | stopped or gone |
//! |------------------------------------|------------------------|-----------------------|-----------------|
//! | not running (reaped, failed, done) | adopt: wake it here    | nothing               | nothing         |
//! | booting, crashing                  | nothing (a start runs) | nothing               | nothing         |
//! | active, idle                       | nothing                | sleep it here         | stopped by someone: stop it here; by itself: nothing (its process ends, a crash) |
//! | off (and not running)              | stop it there          | stop it there         | nothing         |
//!
//! Awake there is its process running, ready or not (`ready.rs`): starting, ready and late are brought together alike, and
//! told apart in what the stack says.
//!
//! While the daemon is not following the engine (it has not connected, or the connection dropped) the phase is
//! unknown: nothing is done, and the stack says `unknown`, never the last phase it heard. What the stack says of a
//! container block is the engine's phase ([`shown`]); its own instance state adds only what the engine cannot know.
//!
//! Adopted, the container is the stack's again: its process attaches (the start is `unchanged`), its log is the
//! stack's, and it sleeps after the stack's idle time. One that cannot be adopted (the wake fails) is put to sleep
//! there instead: nothing of the stack's runs behind its daemon's back. Except one that is not ready yet, or is late: it
//! may be in the middle of its first start, and is left to run.

use doze_containers_proto::control::{ContainerPhase, ContainerView, ReadyState};
use doze_engine::State;
use doze_engine::ready::Late;

/// What the engine has a stack's container doing, as far as the stack cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Seen {
    /// Not known: the daemon is not following the engine now (it has not connected, or the connection dropped).
    /// Said as unknown, never as the last thing heard.
    #[default]
    Unknown,
    /// No such container.
    Gone,
    /// Made and never started, or exited by itself.
    Stopped,
    /// Stopped by someone (`docker stop`, `dzc stop`: the engine says who): a stop, not a crash. Its stack's
    /// instance is stopped too, cleanly, and the next connection wakes it.
    Halted,
    /// Asleep: its process ended, its ports held; a connection to them wakes it.
    Asleep,
    /// Its process runs and the engine is still waiting for it to be ready.
    Starting,
    /// Running, waking, or dozing (frozen in place, thawed by a connection).
    Awake,
    /// Running, but not ready in the time it was given: left to run, and awake once a look of the engine's passes.
    Late,
}

/// What the engine says of a container.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Heard {
    /// What it has it doing.
    pub seen: Seen,
    /// Of a late one ([`Seen::Late`]): what was missing, and whether it may be put to sleep. The engine decides that,
    /// and the stack's idle rule follows it.
    pub late: Option<Late>,
    /// Of one awake: its TCP ports beside the main one that do not listen, by their number in the container.
    pub shut: Vec<u16>,
    /// Of one awake: its main port, when that decides whether it is ready and does not listen as far as the engine says,
    /// whose list can be old. It makes nothing late that was ready, and nothing ready that is late ([`Heard::after`]).
    pub main_shut: Option<u16>,
}

impl From<Seen> for Heard {
    fn from(seen: Seen) -> Self {
        Self {
            seen,
            ..Self::default()
        }
    }
}

impl Heard {
    /// What the engine's view of it says (`None`: no such container).
    #[must_use]
    pub fn of_view(v: Option<&ContainerView>) -> Self {
        let seen = Seen::of_view(v);
        let ready = v
            .and_then(|v| v.ready.as_ref())
            .filter(|_| seen == Seen::Late);
        let late = ready.map(|r| Late {
            why: r.why.clone().unwrap_or_else(|| "not ready in time".into()),
            setting_up: r.setting_up,
        });
        Self {
            seen,
            late,
            ..Self::default()
        }
    }

    /// What is heard now, of one of which `held` was heard before. The engine calls one ready once any port of it listens,
    /// so one that was late is late until its main port does.
    #[must_use]
    pub fn after(self, held: &Heard) -> Heard {
        match (self.main_shut, &held.late) {
            (Some(port), Some(late)) if self.seen == Seen::Awake => Heard {
                seen: Seen::Late,
                late: Some(Late {
                    why: shut_said(port),
                    setting_up: late.setting_up,
                }),
                ..Heard::default()
            },
            _ => self,
        }
    }
}

/// Why one is late of which only its main port is missing.
#[must_use]
pub(super) fn shut_said(port: u16) -> String {
    format!("port {port} does not listen")
}

impl Seen {
    /// The engine's phase, or none.
    #[must_use]
    pub fn of(phase: Option<ContainerPhase>) -> Seen {
        match phase {
            None => Seen::Gone,
            Some(ContainerPhase::Created | ContainerPhase::Exited) => Seen::Stopped,
            Some(ContainerPhase::Asleep) => Seen::Asleep,
            Some(ContainerPhase::Running | ContainerPhase::Waking | ContainerPhase::Dozing) => {
                Seen::Awake
            }
        }
    }

    /// What the engine has the container doing, from its view of it (`None`: no such container).
    #[must_use]
    pub fn of_view(v: Option<&ContainerView>) -> Seen {
        let Some(v) = v else {
            return Seen::Gone;
        };
        let ready = v.ready.as_ref().map(|r| r.state);
        match (Seen::of(Some(v.phase)), ready) {
            (Seen::Stopped, _) if v.stopped_by.is_some() => Seen::Halted,
            (Seen::Awake, Some(ReadyState::Starting)) => Seen::Starting,
            (Seen::Awake, Some(ReadyState::NotReady)) => Seen::Late,
            (seen, _) => seen,
        }
    }

    /// Whether its process is up, ready or not.
    #[must_use]
    pub const fn up(self) -> bool {
        matches!(self, Seen::Starting | Seen::Awake | Seen::Late)
    }

    /// The word the daemon's view carries for it (`InstanceView::container`): `starting`, `awake`, `not-ready`,
    /// `asleep`, `stopped`, `gone` or `unknown`. Never empty: an empty word is a daemon that does not follow the engine.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Seen::Unknown => "unknown",
            Seen::Gone => "gone",
            Seen::Stopped | Seen::Halted => "stopped",
            Seen::Asleep => "asleep",
            Seen::Starting => "starting",
            Seen::Awake => "awake",
            Seen::Late => "not-ready",
        }
    }
}

/// The state word the stack says for a container block: the engine's phase, with what only the stack knows laid over
/// it (a wake under way, a failure, a crash's restart). The stack keeps no awake or asleep of its own for it: its
/// instance's state is read only for those. `None`: the instance's own word stands (it is no container).
#[must_use]
pub fn shown(state: State, seen: Seen) -> &'static str {
    match (seen, state) {
        (Seen::Unknown, _) => "unknown",
        // Awake in the engine: the stack's word while its process holds it (active, idle), else awake.
        (Seen::Awake | Seen::Late, State::Active | State::Idle | State::Booting) => state.as_str(),
        (Seen::Awake | Seen::Late, _) => State::Active.as_str(),
        // Not ready yet, whoever started it: a wake under way.
        (Seen::Starting, _) => State::Booting.as_str(),
        // Not awake in the engine: a wake under way, or why the last one did not take, or asleep.
        (_, State::Booting | State::Crashing | State::Failed) => state.as_str(),
        _ => State::Reaped.as_str(),
    }
}

/// What brings the two pictures together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    /// They agree.
    Nothing,
    /// Wake the instance in the stack: its process takes the running container up.
    Adopt,
    /// Put the container to sleep in the engine.
    SleepThere,
    /// Stop the container in the engine.
    StopThere,
    /// Stop the instance in the stack (its process puts the container to sleep, which it already is).
    SleepHere,
}

/// The table above: what is done when the stack says `state` (taken out of the run: `off`) and the engine `seen`.
#[must_use]
pub fn reconcile(state: State, off: bool, seen: Seen) -> Fix {
    let running = matches!(
        state,
        State::Booting | State::Active | State::Idle | State::Crashing
    );
    match (off, running, seen) {
        // Not following the engine: nothing is decided on a guess. Stopped by itself: its process ends (a crash).
        (_, _, Seen::Unknown | Seen::Gone | Seen::Stopped) => Fix::Nothing,
        // Being taken out now: its stop puts the container to sleep, and the daemon then stops it.
        (true, true, _) => Fix::Nothing,
        (true, false, Seen::Starting | Seen::Awake | Seen::Late | Seen::Asleep) => Fix::StopThere,
        (true, false, Seen::Halted) => Fix::Nothing,
        (false, true, Seen::Asleep | Seen::Halted)
            if matches!(state, State::Active | State::Idle) =>
        {
            Fix::SleepHere
        }
        (false, false, Seen::Starting | Seen::Awake | Seen::Late) => Fix::Adopt,
        (false, _, _) => Fix::Nothing,
    }
}

/// A verb whose outcome the daemon checks in the engine once the stack has done it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// `sleep` (and `down` of one instance): not awake.
    Sleep,
    /// `off`: not up at all, so no connection wakes it.
    Off,
}

impl Asked {
    /// What was being done, for a sentence: `putting it to sleep`.
    #[must_use]
    pub const fn doing(self) -> &'static str {
        match self {
            Asked::Sleep => "putting it to sleep",
            Asked::Off => "turning it off",
        }
    }
}

/// Once the stack has done `asked` (the instance is not running): what the engine must still be told.
#[must_use]
pub fn after(asked: Asked, seen: Seen) -> Fix {
    match asked {
        Asked::Sleep if seen.up() => Fix::SleepThere,
        Asked::Off if seen.up() || seen == Seen::Asleep => Fix::StopThere,
        _ => Fix::Nothing,
    }
}

#[cfg(test)]
#[path = "truth_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "truth_said_tests.rs"]
mod said_tests;
