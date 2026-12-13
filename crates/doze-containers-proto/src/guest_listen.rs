//! A running container's listening ports: how the engine finds the port a container's `.doze` name is fronted to
//! when nothing says (doze-containers, names for every container), and what a container's page says it listens on.
//! The agent reads them from the container's own network namespace; the engine then probes each through the dial
//! port for what it speaks.

use serde::{Deserialize, Serialize};

/// The agent's feature (in [`crate::guest::Capabilities::features`]) that says it answers
/// [`crate::guest::Op::Listening`]. An agent without it is not asked: the engine goes by the exposed ports alone.
pub const LISTENING_FEATURE: &str = "listening";

/// The agent's feature that says it answers [`crate::guest::Op::Listeners`]: the ports on its loopback alone as
/// well. An agent without it is asked [`crate::guest::Op::Listening`], and the loopback ports are not known.
pub const LISTENERS_FEATURE: &str = "listeners";

/// The most ports one answer lists: a container listening on more is told on the lowest this many (in each of
/// [`Listeners`]' lists).
pub const LISTENING_MOST: usize = 64;

/// A running container's listening TCP ports, split by who can reach them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listeners {
    /// Those on every address or on one of its interfaces', lowest first: what [`crate::guest::Op::Listening`]
    /// answers.
    #[serde(default)]
    pub open: Vec<u16>,
    /// Those on its loopback alone (127.0.0.1, `::1`), lowest first: only a program inside the container reaches
    /// them. A port also listened on in `open` is not here.
    #[serde(default)]
    pub loopback: Vec<u16>,
}
