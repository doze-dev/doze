//! A running container's listening ports: how the engine finds the port a container's `.doze` name is fronted to
//! when nothing says (doze-containers, names for every container). The agent reads them from the container's own
//! network namespace; the engine then probes each through the dial port for what it speaks.

/// The agent's feature (in [`crate::guest::Capabilities::features`]) that says it answers
/// [`crate::guest::Op::Listening`]. An agent without it is not asked: the engine goes by the exposed ports alone.
pub const LISTENING_FEATURE: &str = "listening";

/// The most ports one answer lists: a container listening on more is told on the lowest this many.
pub const LISTENING_MOST: usize = 64;
