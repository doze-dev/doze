//! Opening a TCP connection to a host with both IPv6 and IPv4 addresses, so that a family the network silently drops
//! costs a quarter of a second, not the request: Happy Eyeballs v2 (RFC 8305), once, for every blocking client doze
//! has.
//!
//! Who uses it:
//! - doze-fetch, doze's own HTTP client (the registry, the update check, engine and module archives), where it began;
//! - the container engine's registry transport (the doze-containers repository, through the SDK tag), which pulled
//!   images through ureq's own one-after-another connector and spent about 10 s on a dead IPv6 address for every new
//!   connection.
//!
//! Two layers:
//! - by default, with no dependencies, the race itself: [`race`], the order it tries addresses in ([`interleave`]),
//!   and its account of a race nothing won ([`Tried`], [`Ended`]). Anything that opens a `TcpStream` can use it.
//! - feature `ureq`: the race as ureq's TCP step. `connector` is the whole connector chain for
//!   `ureq::Agent::with_parts`, so no caller spells the chain; a race that opened nothing reaches the caller as
//!   `Raced` inside ureq's error. The chain is ureq's default one (a CONNECT proxy, TCP, rustls) without SOCKS:
//!   plain `http://` passes through the rustls step untouched, `https://` needs the agent's config to name a crypto
//!   provider (ureq is built with `rustls-no-provider`; each caller brings its own and its own roots).
//!
//! The one place ureq's version is pinned. The connector is written against `ureq::unversioned::*`, which ureq
//! exempts from semver, so the pin is exact (`=`), and it is re-exported here as `doze_dial::ureq`: a crate that dials with
//! this one takes ureq from it and declares no ureq of its own, so two versions, or a connector built against one
//! and an agent from another, cannot happen. Feature `gzip` turns on ureq's gzip for the callers that want it. Move
//! the pin on purpose, and run this crate's tests and doze-fetch's when you do.
//!
//! What it does not do: resolve names (the caller's resolver answers, and its order is kept), race on an async
//! runtime (doze-runtime's `connect` is that, for tokio), or notice a path that connects and then drops large
//! packets.

mod race;

pub use race::{ATTEMPT_DELAY, Dial, Ended, Tried, dial, interleave, race};

#[cfg(feature = "ureq")]
mod connect;
#[cfg(feature = "ureq")]
mod socket;

#[cfg(feature = "ureq")]
pub use ::ureq;
#[cfg(feature = "ureq")]
pub use connect::{Eyeballs, Raced, connector};
#[cfg(feature = "ureq")]
pub use socket::Socket;
