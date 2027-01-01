//! Proof that a process is the one doze started: what a sweep of recorded pids needs before it may signal anything.
//!
//! A pid alone proves nothing: the system hands a dead process's number to the next one. Three things do:
//!
//! - a [`mark`]: what the system keeps for a process from its start and never changes (on Linux the boot's id and the
//!   start in ticks of the boot clock; on macOS the start the kernel recorded at the spawn, to the microsecond; on
//!   Windows when it was made). Two reads that agree are one process. A step of the wall clock moves neither.
//! - a token ([`new_token`]) put in the environment of every tree doze spawns ([`TREE_VAR`]) and inherited by all its
//!   descendants: [`carries`] reads a process's environment for it. Only this user's processes can be read, so a
//!   process that carries the token is this user's too.
//! - the boot ([`boot_secs`]): a record with no mark that was written before it is not of this boot.
//!
//! Each look says "could not look" apart from "no": a caller treats the first as doubt and signals nothing. No look
//! starts a program: Linux reads `/proc`, macOS asks the kernel through libproc and sysctl. Windows says the
//! mark, and whether a process is there.

use std::io;

/// The environment variable every spawned tree carries: its value is the tree's token.
pub const TREE_VAR: &str = "DOZE_TREE";

/// A token for one tree: lowercase hexadecimal digits and dashes, different for every call and every daemon.
pub fn new_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{nanos:x}-{n:x}", std::process::id())
}

/// Whether a pid, or a process group, is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// There, and this user may signal it.
    Here,
    /// There, but another user's (the probe says `EPERM`): never doze's to signal.
    NotOurs,
    /// Nothing is there.
    Gone,
}

/// Whether process `pid` is there. One that has exited and only waits to be reaped is gone: nothing runs there.
pub fn presence(pid: u32) -> Presence {
    imp::presence(pid, false)
}

/// Whether the process group `pgid` has a member.
pub fn group_presence(pgid: u32) -> Presence {
    imp::presence(pgid, true)
}

/// Whether process `pid` was stopped where it stands (Ctrl-Z in its terminal) and not continued since. `false` also where
/// the system does not say.
pub fn stopped(pid: u32) -> bool {
    pid != 0 && imp::stopped(pid)
}

/// What identifies process `pid` for as long as it lives; `None` when it is gone or the system would not say.
pub fn mark(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    imp::mark(pid)
}

/// When the machine started, in Unix seconds; `None` where the system would not say.
pub fn boot_secs() -> Option<u64> {
    imp::boot_secs()
}

/// Which start of the computer this is: another word after each restart, the same one until then, whatever the clock
/// does. `None` where the system would not say (Windows).
pub fn boot_id() -> Option<String> {
    imp::boot_id()
}

/// The live processes of group `pgid`, whoever owns them (a process that has exited and not been reaped is not
/// one).
///
/// # Errors
/// The look failed: the caller knows nothing about the group.
pub fn group_members(pgid: u32) -> io::Result<Vec<u32>> {
    imp::group_members(pgid)
}

/// Whether process `pid`'s environment carries `token` in [`TREE_VAR`]. `None` when the environment could not be
/// read (the process went, or the look failed). Two kinds of process read as not carrying it though they do: one
/// that rewrote its own environment area (PostgreSQL's workers, for their title), and on macOS a program of the
/// system's own (`/bin/sh`, `/bin/sleep`), whose environment the kernel shows to nobody. Both err to "not proven".
pub fn carries(pid: u32, token: &str) -> Option<bool> {
    if pid == 0 || token.is_empty() {
        return Some(false);
    }
    imp::carries(pid, &format!("{TREE_VAR}={token}"))
}

/// The command line of process `pid`, its arguments with spaces between; `None` when it is gone or could not be
/// read.
pub fn command(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    imp::command(pid).filter(|c| !c.trim().is_empty())
}

/// The arguments of process `pid`, the program first, each whole; `None` when it is gone or could not be read.
pub fn arguments(pid: u32) -> Option<Vec<String>> {
    if pid == 0 {
        return None;
    }
    imp::arguments(pid).filter(|a| !a.is_empty())
}

/// The environment process `pid` was started with; `None` when it is gone or could not be read (as [`carries`] says).
/// macOS leaves it out for some programs, and it is empty then.
pub fn environment(pid: u32) -> Option<Vec<(String, String)>> {
    if pid == 0 {
        return None;
    }
    imp::environment(pid)
}

/// `NAME=value` as its two halves.
#[cfg(unix)]
fn pair(entry: &[u8]) -> Option<(String, String)> {
    let text = String::from_utf8_lossy(entry);
    let (name, value) = text.split_once('=')?;
    (!name.is_empty()).then(|| (name.to_owned(), value.to_owned()))
}

/// The live processes of this process's own user. On Windows, where none of the rest can be read of one, there are none.
///
/// # Errors
/// The look failed: nothing is known.
pub fn own() -> io::Result<Vec<u32>> {
    imp::own()
}

/// When process `pid` started, in Unix seconds, where the system keeps it apart from the wall clock's steps
/// (macOS); `None` elsewhere or when it is gone.
pub fn started_secs(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    imp::started_secs(pid)
}

/// The same to the microsecond, since the Unix epoch.
#[cfg(target_os = "macos")]
pub(crate) fn started(pid: u32) -> Option<std::time::Duration> {
    imp::started(pid)
}

/// Signals the one process `pid` (never its group) if its environment carries `token` at the moment of the
/// signal: `ask` says how it is asked to stop, `None` kills it. The environment is read again here, since the
/// number may have changed hands after an earlier look; on Linux the process is held open while it is read and
/// signalled (a pidfd, where the kernel has them), so the signal cannot reach another process. `Ok(false)` when
/// nothing was signalled: it has gone, or it no longer carries the token.
///
/// # Errors
/// The system refused the signal.
pub fn signal_carrier(pid: u32, token: &str, ask: Option<crate::process::Ask>) -> io::Result<bool> {
    if pid == 0 || token.is_empty() {
        return Ok(false);
    }
    imp::signal_carrier(pid, &format!("{TREE_VAR}={token}"), ask)
}

/// Kills the one process `pid` (never its group). A pid that is not there is not an error.
pub fn kill_one(pid: u32) -> io::Result<()> {
    imp::signal_one(pid, None).map(|_| ())
}

#[cfg(unix)]
mod imp {
    use super::Presence;
    use rustix::io::Errno;
    use rustix::process::{Pid, Signal};

    pub(super) use super::look::{
        arguments, boot_id, boot_secs, carries, command, environment, group_members, mark, own,
        stopped,
    };

    #[cfg(target_os = "macos")]
    pub(super) use super::look::{started, started_secs};

    #[cfg(not(target_os = "macos"))]
    pub(super) fn started_secs(_pid: u32) -> Option<u64> {
        None
    }

    fn pid_of(pid: u32) -> Option<Pid> {
        i32::try_from(pid).ok().and_then(Pid::from_raw)
    }

    pub(super) fn presence(raw: u32, group: bool) -> Presence {
        let Some(pid) = pid_of(raw) else {
            return Presence::Gone;
        };
        let probe = if group {
            rustix::process::test_kill_process_group(pid)
        } else {
            rustix::process::test_kill_process(pid)
        };
        match probe {
            Ok(()) if !group && super::look::zombie(raw) => Presence::Gone,
            Ok(()) => Presence::Here,
            Err(Errno::PERM) => Presence::NotOurs,
            Err(_) => Presence::Gone,
        }
    }

    fn signal(ask: Option<crate::process::Ask>) -> Signal {
        match ask {
            Some(crate::process::Ask::Terminate) => Signal::TERM,
            Some(crate::process::Ask::Interrupt) => Signal::INT,
            None => Signal::KILL,
        }
    }

    /// Holds the process open, reads its environment, signals through the hold. Only a kernel without pidfds
    /// (before 5.3: `ENOSYS`), or one where a sandbox forbids the call (`EPERM`), reads and then signals by number.
    /// Any other failure to hold the process means nothing is signalled.
    #[cfg(target_os = "linux")]
    pub(super) fn signal_carrier(
        pid: u32,
        entry: &str,
        ask: Option<crate::process::Ask>,
    ) -> std::io::Result<bool> {
        use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};
        let Some(p) = pid_of(pid) else {
            return Ok(false);
        };
        let held = match pidfd_open(p, PidfdFlags::empty()) {
            Ok(fd) => Some(fd),
            Err(Errno::SRCH) => return Ok(false),
            Err(Errno::NOSYS | Errno::PERM) => None,
            Err(e) => return Err(e.into()),
        };
        if carries(pid, entry) != Some(true) {
            return Ok(false);
        }
        let Some(held) = held else {
            return signal_one(pid, ask);
        };
        match pidfd_send_signal(&held, signal(ask)) {
            Ok(()) => Ok(true),
            Err(Errno::SRCH) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn signal_carrier(
        pid: u32,
        entry: &str,
        ask: Option<crate::process::Ask>,
    ) -> std::io::Result<bool> {
        if carries(pid, entry) != Some(true) {
            return Ok(false);
        }
        signal_one(pid, ask)
    }

    /// Whether the signal reached a process: `false` when nothing has the number.
    pub(super) fn signal_one(pid: u32, ask: Option<crate::process::Ask>) -> std::io::Result<bool> {
        let Some(pid) = pid_of(pid) else {
            return Ok(false);
        };
        match rustix::process::kill_process(pid, signal(ask)) {
            Ok(()) => Ok(true),
            Err(Errno::SRCH) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Presence;

    pub(super) use super::look::mark;

    /// It has no groups of processes: a dead daemon's Job objects ended every tree it started.
    pub(super) fn presence(pid: u32, group: bool) -> Presence {
        match pid {
            _ if group => Presence::Gone,
            pid if crate::process::alive_own(pid) => Presence::Here,
            pid if crate::process::alive(pid) => Presence::NotOurs,
            _ => Presence::Gone,
        }
    }

    pub(super) fn stopped(_pid: u32) -> bool {
        false
    }

    pub(super) fn boot_secs() -> Option<u64> {
        None
    }

    pub(super) fn boot_id() -> Option<String> {
        None
    }

    pub(super) fn group_members(_pgid: u32) -> std::io::Result<Vec<u32>> {
        Ok(Vec::new())
    }

    pub(super) fn carries(_pid: u32, _entry: &str) -> Option<bool> {
        None
    }

    pub(super) fn command(_pid: u32) -> Option<String> {
        None
    }

    pub(super) fn arguments(_pid: u32) -> Option<Vec<String>> {
        None
    }

    pub(super) fn environment(_pid: u32) -> Option<Vec<(String, String)>> {
        None
    }

    pub(super) fn own() -> std::io::Result<Vec<u32>> {
        Ok(Vec::new())
    }

    pub(super) fn started_secs(_pid: u32) -> Option<u64> {
        None
    }

    pub(super) fn signal_one(
        _pid: u32,
        _ask: Option<crate::process::Ask>,
    ) -> std::io::Result<bool> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub(super) fn signal_carrier(
        _pid: u32,
        _entry: &str,
        _ask: Option<crate::process::Ask>,
    ) -> std::io::Result<bool> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

#[cfg(target_os = "linux")]
#[path = "identity/linux.rs"]
mod look;

#[cfg(target_os = "macos")]
#[path = "identity/macos.rs"]
mod look;

#[cfg(windows)]
#[path = "identity/windows.rs"]
mod look;

/// Elsewhere nothing can be looked up, so nothing is ever proven.
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
mod look {
    pub(crate) fn zombie(_pid: u32) -> bool {
        false
    }

    pub(crate) fn mark(_pid: u32) -> Option<String> {
        None
    }

    pub(crate) fn stopped(_pid: u32) -> bool {
        false
    }

    pub(crate) fn boot_secs() -> Option<u64> {
        None
    }

    pub(crate) fn boot_id() -> Option<String> {
        None
    }

    pub(crate) fn group_members(_pgid: u32) -> std::io::Result<Vec<u32>> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub(crate) fn carries(_pid: u32, _entry: &str) -> Option<bool> {
        None
    }

    pub(crate) fn command(_pid: u32) -> Option<String> {
        None
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_plain_and_never_twice_the_same() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'), "{a}");
    }

    #[test]
    fn this_process_is_here_and_pid_zero_is_nothing() {
        assert_eq!(presence(std::process::id()), Presence::Here);
        assert_eq!(presence(0), Presence::Gone);
        assert_eq!(mark(0), None);
        assert_eq!(carries(std::process::id(), ""), Some(false));
    }

    /// What the kernel gives for a process's arguments is a count, the path, padding, the arguments and then the
    /// environment: the two are told apart by the count, so an argument that looks like the token is not one.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_environment_is_told_from_the_arguments() {
        let mut data = 2i32.to_ne_bytes().to_vec();
        data.extend_from_slice(b"/bin/x\0\0\0x\0DOZE_TREE=arg\0HOME=/h\0DOZE_TREE=env\0\0junk\0");
        let (args, env) = super::look::split(&data).unwrap();
        assert_eq!(args, [&b"x"[..], b"DOZE_TREE=arg"]);
        assert_eq!(env, [&b"HOME=/h"[..], b"DOZE_TREE=env"]);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn one_that_is_stopped_is_told_from_one_that_runs() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let pid = child.id();
        let signal = |how: &str| {
            let of = [how, &pid.to_string()];
            let done = std::process::Command::new("/bin/kill").args(of).status();
            assert!(done.unwrap().success());
        };
        let becomes = |is: bool| {
            let from = std::time::Instant::now();
            while stopped(pid) != is {
                assert!(from.elapsed() < std::time::Duration::from_secs(5));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        becomes(false);
        signal("-STOP");
        becomes(true);
        signal("-CONT");
        becomes(false);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!stopped(pid) && !stopped(0));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn this_start_of_the_computer_has_one_name() {
        let id = boot_id().unwrap();
        assert!(id.len() >= 32 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
        assert_eq!(boot_id(), Some(id));
    }

    /// A child that has exited and was not reaped is gone: nothing runs there.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn an_unreaped_child_is_gone() {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        let pid = child.id();
        let from = std::time::Instant::now();
        while presence(pid) != Presence::Gone {
            assert!(from.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(group_members(pid).ok().filter(|m| m.contains(&pid)), None);
        child.wait().unwrap();
    }
}
