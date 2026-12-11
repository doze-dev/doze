//! The light client of Doze Containers: what the doze CLI, the app and doze-aws link to talk to the engine
//! (`doze-containersd`) over its control protocol, without linking the engine.
//!
//! - [`control`], [`Fault`], [`ErrorCode`], [`StreamTicket`], [`wire`]: the protocol's types and codec, re-exported
//!   from `doze-containers-proto` (one set of wire types, held to the protocol's golden tests there).
//! - [`Client`] (Unix): one blocking connection; the hello and its protocol check ([`ConnectError`]), unary
//!   requests, streams (`events {since}`, `stats`, a pull), and the byte streams that tickets stand for.
//! - [`dirs`]: where the engine keeps things under Doze's home, computed the same way on both sides.
//!
//! What it costs a program that links it is measured in `docs/port/weight.md` ("doze-containers-client"). Its
//! API is blocking; from an async runtime call it on a blocking thread.

pub mod dirs;
mod error;
pub mod front_door;
pub mod launchd;
pub mod uninstalled;

#[cfg(unix)]
mod client;
#[cfg(all(unix, feature = "test-support"))]
pub mod fake;
#[cfg(unix)]
mod polled;

#[cfg(unix)]
pub use client::Client;
pub use doze_containers_proto::{CONTROL_PROTO, ErrorCode, Fault, StreamTicket, control, wire};
pub use error::ConnectError;

/// The control socket in a run directory.
#[must_use]
pub fn socket(run: &std::path::Path) -> std::path::PathBuf {
    run.join(dirs::CONTROL_SOCKET)
}
