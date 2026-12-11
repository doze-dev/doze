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
//! | active, idle                       | nothing                | sleep it here         | nothing (its process ends) |
//! | off (and not running)              | stop it there          | stop it there         | nothing         |
//!
//! Adopted, the container is the stack's again: its process attaches (the start is `unchanged`), its log is the
//! stack's, and it sleeps after the stack's idle time. One that cannot be adopted (the wake fails) is put to sleep
//! there instead: nothing of the stack's runs behind its daemon's back.

use doze_containers_proto::control::ContainerPhase;
use doze_engine::State;

/// What the engine has a stack's container doing, as far as the stack cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// No such container.
    Gone,
    /// Made and never started, or exited.
    Stopped,
    /// Asleep: its process ended, its ports held; a connection to them wakes it.
    Asleep,
    /// Running, waking, or dozing (frozen in place, thawed by a connection).
    Awake,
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
        (_, _, Seen::Gone | Seen::Stopped) => Fix::Nothing,
        // Being taken out now: its stop puts the container to sleep, and the daemon then stops it.
        (true, true, _) => Fix::Nothing,
        (true, false, Seen::Awake | Seen::Asleep) => Fix::StopThere,
        (false, true, Seen::Asleep) if matches!(state, State::Active | State::Idle) => {
            Fix::SleepHere
        }
        (false, false, Seen::Awake) => Fix::Adopt,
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
    match (asked, seen) {
        (Asked::Sleep, Seen::Awake) => Fix::SleepThere,
        (Asked::Off, Seen::Awake | Seen::Asleep) => Fix::StopThere,
        _ => Fix::Nothing,
    }
}

#[cfg(test)]
#[path = "truth_tests.rs"]
mod tests;
