//! What every doze service runs on.
//!
//! - [`Lazy`]: a service that costs nothing until it is used and nothing again once it has been idle.
//! - [`Keyed`]: one [`Lazy`] per key (AWS keeps a service's state apart by region).
//! - [`Expiring`]: the one timer mechanism. A set of deadlines that holds no timer while it is empty.
//! - [`Deadlines`]: one task per key asleep until a [`Lazy`] service next needs asking, and none while nothing is due ([`Due`]: the
//!   same with the wake-up's work left to the service).
//! - [`Clock`]: time as a value passed in, so tests own the clock.
//! - [`Tasks`]: tracked tasks and a clean stop.
//! - [`Rests`]: the lazy services made on a task set, which a tool may tell to rest now.
//! - [`Signals`]: wake-ups by key (a stream, a queue), with the parts each change touched; nothing while nobody watches.
//! - [`DataDirLock`]: one process per data directory.
//! - [`heavy`]: bulk and CPU jobs on the blocking pool take turns, so open and close always find a thread.
//! - [`connect`]: an outbound TCP connection that races IPv6 and IPv4 (Happy Eyeballs).
//!
//! The lifecycle and timer patterns come from spike C (2026-11-08); the lock and the stop handle are
//! extracted from `doze-kafka` and `kafka-server` (A1).

mod clock;
mod connect;
mod deadlines;
mod expiring;
mod heavy;
mod keyed;
mod lazy;
mod lock;
mod rests;
mod signals;
mod tasks;

pub use clock::{Clock, ManualClock, SystemClock};
pub use connect::{ATTEMPT_DELAY, connect};
pub use deadlines::{Deadlines, Due, Fire, LONGEST_NAP, Settle};
pub use expiring::Expiring;
pub use heavy::{HEAVY_TURNS, free_turns, heavy};
pub use keyed::{KeyError, Keyed, MAX_KEYS};
pub use lazy::{Ctx, Error, Lazy, Service};
pub use lock::{DataDirLock, LockError, private_dir};
pub use rests::{Rested, Rests, Seen};
pub use signals::{Signal, Signals};
pub use tasks::Tasks;
