//! The network daemon is the preferred holder of the zone's resolver (owner, 2026-12-05).
//!
//! Every doze program joins the take-over loop for the resolver ([`crate::resolver`]), and whoever holds it answers for
//! all. Left to first-come, a stack's daemon could end up holding it, and then:
//! - a `kill -9` of it wrote nothing, so the zone was dark until a peer's timer ran out (`standby::STANDBY`, 10 s),
//!   where the network daemon would have been started again by launchd at once;
//! - every restart of the network daemon (setup, `kick-netd`, a crash) handed the socket to a stack, and it never got
//!   it back while any stack ran;
//! - the zone was answered by a stack daemon's code, not the newly installed network daemon's.
//!
//! So the network daemon records itself in [`NETD_RESOLVER_FILE`] beside the registry as it starts its resolver: its
//! pid, when it started, and the address it serves. A program serving the same address asks [`Prefer::check`] before
//! it binds and while it serves:
//! - [`Netd::Starting`] (the file is under [`FRESH`] old): it stands back and does not try the bind, so the daemon
//!   gets it; while serving, it hands the socket back;
//! - [`Netd::Up`]: it tries the bind and stands back when the daemon has it. If the bind succeeds the daemon runs but
//!   does not answer (its resolver failed in a process that lives on): the program serves, and never stands back for
//!   that daemon again ([`Prefer::not_serving`]);
//! - [`Netd::Absent`]: no daemon for this address, a dead one, or a pid now another process's (its start time differs
//!   from the one recorded, or cannot be read): the first-come loop between programs, as before.
//!
//! The daemon removes the file when asked to stop, so a program takes over at once rather than at its timer. While it
//! waits for its address block (`netd::wait_for_block`) it has not written the file yet, so programs serve meanwhile.
//! A daemon from before this file (netd 6 on macOS, 3 on Linux) never writes it, and nothing stands back for it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The file beside a zone's registry recording the network daemon that serves its resolver: `<pid> <start> <addr>`,
/// the start in seconds since the epoch.
pub const NETD_RESOLVER_FILE: &str = "netd.resolver";

/// How the network daemon signs the registry while it holds a socket (`netd::OWNER`).
pub const NETD_OWNER: &str = "doze-netd";

/// How long after the daemon wrote its file a program does not even try the bind: the daemon is starting, and a
/// program serving hands the socket back. Past it, a daemon whose socket can be bound is not answering.
pub const FRESH: Duration = Duration::from_secs(10);

/// How far two readings of one process's start may differ: macOS says it to the second, counted back from now.
const SLACK: u64 = 2;

/// What a program found about the network daemon for its address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Netd {
    /// None, or none that counts: the programs share the socket first-come.
    Absent,
    /// Started within [`FRESH`]: leave it the socket.
    Starting,
    /// Running: it should hold the socket.
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Id {
    pid: u32,
    start: u64,
}

/// One program's view of the network daemon serving its resolver's address.
#[allow(missing_debug_implementations, reason = "it holds a function")]
pub struct Prefer {
    file: PathBuf,
    addr: String,
    /// When a process started (the system's answer); a test stands in.
    started: fn(u32) -> Option<SystemTime>,
    /// The daemon whose start was confirmed (asked once per daemon: on macOS it takes a `ps`), and the one found not
    /// answering.
    known: Mutex<(Option<Id>, Option<Id>)>,
    looks: AtomicU32,
}

impl Prefer {
    /// For the resolver at `addr` of the zone whose home is `home`.
    pub fn for_home(home: &Path, addr: &str) -> Prefer {
        Prefer::at(home.join(NETD_RESOLVER_FILE), addr)
    }

    pub(crate) fn at(file: PathBuf, addr: &str) -> Prefer {
        Prefer {
            file,
            addr: addr.to_owned(),
            started: doze_os::process::started_at,
            known: Mutex::new((None, None)),
            looks: AtomicU32::new(0),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn with_started(mut self, f: fn(u32) -> Option<SystemTime>) -> Prefer {
        self.started = f;
        self
    }

    /// How many times it was asked (each is a wakeup of the program asking).
    pub fn looks(&self) -> u32 {
        self.looks.load(Ordering::Relaxed)
    }

    fn known(&self) -> std::sync::MutexGuard<'_, (Option<Id>, Option<Id>)> {
        self.known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the daemon is now. A process's start is read off the runtime (a `ps` on macOS), once per daemon.
    pub async fn check(&self) -> Netd {
        self.looks.fetch_add(1, Ordering::Relaxed);
        let Some((id, addr, written)) = read(&self.file) else {
            return Netd::Absent;
        };
        if addr != self.addr || id.pid == std::process::id() || !doze_os::process::alive(id.pid) {
            return Netd::Absent;
        }
        let (good, failed) = *self.known();
        if failed == Some(id) {
            return Netd::Absent;
        }
        if good != Some(id) {
            let started = self.started;
            let at = tokio::task::spawn_blocking(move || started(id.pid))
                .await
                .ok()
                .flatten();
            // Unreadable is not the daemon: a stale file must never hold a program back.
            let Some(secs) = at.and_then(|t| t.duration_since(UNIX_EPOCH).ok()) else {
                return Netd::Absent;
            };
            if secs.as_secs().abs_diff(id.start) > SLACK {
                return Netd::Absent;
            }
            self.known().0 = Some(id);
        }
        let age = SystemTime::now()
            .duration_since(written)
            .unwrap_or_default();
        if age < FRESH {
            Netd::Starting
        } else {
            Netd::Up
        }
    }

    /// The daemon last seen [`Netd::Up`] let this program bind its socket: it is not answering, and is never stood back
    /// for again (a daemon started since is another).
    pub fn not_serving(&self) {
        let mut k = self.known();
        k.1 = k.0;
    }

    /// The pid of the daemon last confirmed, for the log.
    pub fn pid(&self) -> Option<u32> {
        self.known().0.map(|i| i.pid)
    }
}

/// The network daemon recorded beside the registry in `home` that has been up past [`FRESH`] (what a program asking
/// [`Prefer::check`] finds [`Netd::Up`]), read without a runtime, for a report: its pid. Then a program holding the
/// resolver should have handed it back; one still holding it is from a doze before this file, and never will.
pub fn netd_up(home: &Path) -> Option<u32> {
    let (id, _, written) = read(&home.join(NETD_RESOLVER_FILE))?;
    if !doze_os::process::alive(id.pid) {
        return None;
    }
    let start = doze_os::process::started_at(id.pid)?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs();
    if start.abs_diff(id.start) > SLACK {
        return None;
    }
    let age = SystemTime::now()
        .duration_since(written)
        .unwrap_or_default();
    (age >= FRESH).then_some(id.pid)
}

fn read(file: &Path) -> Option<(Id, String, SystemTime)> {
    let written = std::fs::metadata(file).ok()?.modified().ok()?;
    let text = std::fs::read_to_string(file).ok()?;
    let mut it = text.split_whitespace();
    let pid = it.next()?.parse().ok()?;
    let start = it.next()?.parse().ok()?;
    let addr = it.next()?.to_owned();
    Some((Id { pid, start }, addr, written))
}

/// Records this process as the network daemon serving `addr` in `file`. Fails where this process's start cannot be
/// read (programs then never stand back for it).
pub fn write_resolver_file(file: &Path, addr: &str) -> std::io::Result<()> {
    let pid = std::process::id();
    let start = doze_os::process::started_at(pid)
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .ok_or_else(|| std::io::Error::other("this process's start time cannot be read"))?;
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, format!("{pid} {} {addr}\n", start.as_secs()))?;
    std::fs::rename(tmp, file)
}

/// Removes `file` if it still names this process (a newer daemon may have written it since).
pub fn remove_resolver_file(file: &Path) {
    let ours = read(file).is_some_and(|(id, _, _)| id.pid == std::process::id());
    if ours {
        let _ = std::fs::remove_file(file);
    }
}

// Unix: the tests stand a `sleep` in for the daemon (no network daemon runs on Windows, so nothing there stands back).
#[cfg(all(test, unix))]
#[path = "prefer_tests.rs"]
pub(crate) mod tests;
