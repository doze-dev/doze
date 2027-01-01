//! doze-engine: a doze stack at run time.
//!
//! - [`lifecycle`]: every instance's state machine, with no I/O (Go's `registry` and the crash decision).
//! - [`Engine`]: wake on demand with one shared start per cold instance, needs woken and held first, the reaper, holders,
//!   pin and off, stop and shutdown, the crash watcher and restart policy.
//! - [`exec`] and [`supervise`]: a plan's processes started in order as doze-os trees, gated on [`ready`], then owned
//!   by a task that reports the first exit; nothing a unit started outlives it.
//! - [`process`]: the built-in process engine (`app`, `service`): argument lists, `$PORT`/`$HOST`/`$DATA`, restart
//!   policy, `setup`/`on_ready`/`stop` [`steps`].
//! - [`stack`]: what the engine runs, built in code ([`Engine::builder`]) until doze-config fills it from doze.hcl.
//!
//! Go is read for *what* (the behaviours are catalogued in docs/lifecycle.md), never for *how*.

pub mod applied;
pub mod bar;
pub mod error;
pub mod events;
pub mod exec;
pub mod explain;
pub mod graph;
pub mod health;
pub mod leftovers;
pub mod lifecycle;
pub mod logs;
pub mod machine;
pub mod modules;
pub mod outside;
pub mod patience;
pub mod pidfile;
pub mod ports;
pub mod porttrap;
pub mod process;
pub mod ready;
pub mod reaper;
pub mod rest;
pub mod restart;
pub mod spoken;
pub mod stack;
pub mod state;
pub mod steps;
pub mod supervise;
pub mod sync;
pub mod tasks;
pub mod warnings;
pub mod watch;
mod work;

mod boot;
mod converge;
mod cut_short;
pub mod doing;
pub mod elsewhere;
mod engine;
mod env_at_start;
mod env_file;
pub mod lost_ports;
mod own_files;
mod saved;
mod saved_since;
mod short;
mod stop;
pub mod stranger;
pub mod taken;

pub use cut_short::CutShort;
pub use engine::{Builder, Engine, Hold};
pub use error::{BuildError, Error, STOPPING};
pub use events::{Cause, Event};
pub use process::{Download, Fetch, Probe, ProcessSpec, Step};
pub use reaper::Background;
pub use restart::{Policy, Restart};
pub use stack::{Endpoint, Need, PlanCtx, Planned, Planner, Service, Sleep, Stack, When};
pub use state::{Holder, Instance, State};
pub use stop::{HURRY_GRACE, REST_WAIT, SHUTDOWN_LIMIT};
