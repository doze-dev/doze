//! The Go doze's stacks as it leaves them on disk, read without the daemon: the record each stack keeps between runs
//! (`<home>/projects/<slug>/project.json`, schema 1), the stack keys the Go app uses (the state folder), the running
//! stacks (their control sockets), and the stale-pid check that tells a socket left behind by a dead daemon from a
//! live one.
//!
//! The record is also written ([`update`], [`save`]), byte for byte as Go writes it; the rest is read-only. The rules
//! are the Go code's (`internal/projects`, `internal/config/paths.go`, `internal/daemon`, `internal/desk/hub`);
//! tests/fixtures holds records the Go code wrote.

pub mod after_restart;
pub mod app;
mod at;
pub mod at_login;
pub mod away;
pub mod deleted;
mod discover;
mod gojson;
pub mod half_way;
pub mod legacy;
pub mod moved;
pub mod moves;
pub mod names_told;
mod paths;
mod rawscan;
mod record;
pub mod settings;
pub mod shared;
pub mod start;
mod write;

pub use at::file_of;
pub use discover::{DaemonPid, Running, daemon_pid, running};
pub use paths::{StackKey, slug};
pub use record::{
    Error, FILE_NAME, Project, Raw, SCHEMA, decode, decode_bytes, ever_ran, is_among, list, load,
};
pub use write::{encode, save, update};

/// The doze home every program shares: `$DOZE_HOME`, else the platform's place (`~/.doze` on macOS and Linux).
pub fn home() -> std::io::Result<std::path::PathBuf> {
    doze_os::home::doze_home()
}
