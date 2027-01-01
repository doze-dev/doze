//! The light client of Doze Containers: what the doze CLI, the app and doze-cloud link to talk to the engine
//! (`doze-containerd`) over its control protocol, without linking the engine.
//!
//! - [`control`], [`Fault`], [`ErrorCode`], [`StreamTicket`], [`wire`]: the protocol's types and codec, re-exported
//!   from `doze-containers-proto` (one set of wire types, held to the protocol's golden tests there).
//! - [`Client`] (Unix): one blocking connection; the hello and its protocol check ([`ConnectError`]), unary
//!   requests, streams (`events {since}`, `stats`, a pull), and the byte streams that tickets stand for.
//! - [`files`]: a container's files as a person browses them, and how their refusals are told apart.
//! - `docker` (Unix): the Docker API on the engine's Docker socket, for what the protocol has no word for.
//! - `follow` (Unix): following the engine without a gap, and resuming on a new connection (`Client::follow`).
//! - [`daemon_runs`]: whether the engine's daemon runs, asked without starting it.
//! - [`patience`]: how long the engine is waited for, and what is said of one that does not answer.
//! - [`dirs`]: where the engine keeps things under Doze's home, computed the same way on both sides.
//! - [`place`]: where the engine is on this machine, the one rule for all who talk to it.
//!
//! Its API is blocking; from an async runtime call it on a blocking thread.

pub mod dirs;
mod error;
pub mod files;
#[cfg(unix)]
mod follow;
pub mod launchd;
// The requests that it limits are Unix's.
#[cfg_attr(not(unix), allow(dead_code))]
pub mod patience;
pub mod place;
mod running;
pub mod uninstalled;

#[cfg(unix)]
mod client;
#[cfg(unix)]
pub mod docker;
#[cfg(all(unix, feature = "test-support"))]
pub mod fake;
#[cfg(unix)]
mod heard;
#[cfg(unix)]
mod polled;

#[cfg(unix)]
pub use client::Client;
pub use doze_containers_proto::{
    CONTROL_PROTO, ErrorCode, Fault, StreamTicket, control, labels, wire,
};
#[cfg(unix)]
pub use doze_local::LocalStream;
pub use error::ConnectError;
pub use running::{daemon_pid, daemon_runs, machine_runs};

/// The control socket in a run directory.
#[must_use]
pub fn socket(run: &std::path::Path) -> std::path::PathBuf {
    run.join(dirs::CONTROL_SOCKET)
}
