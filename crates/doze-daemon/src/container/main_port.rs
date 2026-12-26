//! What decides when a container with `port` blocks is ready: its main port alone, unless the block says what ready is.
//!
//! A port beside it may open later, or never (an image without the page that somebody wrote a block for), and that holds
//! no start: the containers engine keeps a connection to it until it listens. The engine cannot be asked for one port:
//! it looks for one of those that are published, or for all of them. So it is asked for one, as for any container, and its
//! answer says which listen. Where another was first it is asked for all, which has it look again and again, until the main
//! one is among those that listen (`ready.rs`).

use super::request::Want;
use super::truth::{Heard, Seen};
use doze_containers_proto::control::{ContainerPhase, ContainerView};
use doze_containers_proto::guest::LISTENING_MOST;

/// What decides when a container is ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decides {
    /// The engine, by what it was asked for.
    Engine,
    /// This port, once it listens.
    Port(u16),
    /// That it runs: its main port carries UDP alone, of which nobody can tell.
    Running,
}

impl Decides {
    pub(super) fn of(want: &Want) -> Decides {
        let said = want.ready.as_ref().is_some_and(|p| p.kind != "tcp");
        match want.port {
            _ if said || want.beside.is_empty() => Decides::Engine,
            Some(port) if want.protocol.tcp() => Decides::Port(port),
            _ => Decides::Running,
        }
    }

    /// The main port, when it decides and `v` says that it does not listen.
    pub(super) fn shut(self, v: &ContainerView) -> Option<u16> {
        match self {
            Decides::Port(port) if v.listening.is_some() && !listens(v, port) => Some(port),
            _ => None,
        }
    }

    /// `heard` of `v`, less what the engine says because a port beside the main one does not listen.
    pub(super) fn heard(self, heard: Heard, v: Option<&ContainerView>) -> Heard {
        let runs = v.is_some_and(|v| v.phase == ContainerPhase::Running);
        let ready = match self {
            Decides::Engine => false,
            // While it is starting the ports may be those of its last run.
            Decides::Port(port) => heard.seen == Seen::Late && v.is_some_and(|v| listens(v, port)),
            Decides::Running => runs && matches!(heard.seen, Seen::Starting | Seen::Late),
        };
        if ready { Seen::Awake.into() } else { heard }
    }
}

/// Whether `port` listens, as far as the engine says, whose list has the lowest [`LISTENING_MOST`] of them. Past the end of a full list nothing is known of it, and it counts as
/// one that does, as it does to the engine.
pub(super) fn listens(v: &ContainerView, port: u16) -> bool {
    v.listening.as_ref().is_some_and(|l| {
        l.contains(&port) || l.len() >= LISTENING_MOST && l.iter().all(|listed| *listed < port)
    })
}

#[cfg(test)]
#[path = "main_port_tests.rs"]
mod tests;
