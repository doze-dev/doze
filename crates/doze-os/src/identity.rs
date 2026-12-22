//! Proof that a process is the one doze started: what a sweep of recorded pids needs before it may signal anything.
//!
//! A pid alone proves nothing: the system hands a dead process's number to the next one. Three things do:
//!
//! - a [`mark`]: what the system keeps for a process from its start and never changes (on Linux the boot's id and the
//!   start in ticks of the boot clock; on macOS the start as `ps` prints it). Two reads that agree are one process.
//!   A step of the wall clock moves neither.
//! - a token ([`new_token`]) put in the environment of every tree doze spawns ([`TREE_VAR`]) and inherited by all its
//!   descendants: [`carries`] reads a process's environment for it. Only this user's processes can be read, so a
//!   process that carries the token is this user's too.
//! - the boot ([`boot_secs`]): nothing recorded before it is running.
//!
//! Each look says "could not look" apart from "no": a caller treats the first as doubt and signals nothing.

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

/// Whether process `pid` is there.
pub fn presence(pid: u32) -> Presence {
    imp::presence(pid, false)
}

/// Whether the process group `pgid` has a member.
pub fn group_presence(pgid: u32) -> Presence {
    imp::presence(pgid, true)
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
/// system's own (`/bin/sh`, `/bin/sleep`), whose environment the system shows to nobody. Both err to "not proven".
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

/// Asks the one process `pid` to stop (never its group). A pid that is not there is not an error.
pub fn ask_one(pid: u32, ask: crate::process::Ask) -> io::Result<()> {
    imp::signal_one(pid, Some(ask))
}

/// Kills the one process `pid` (never its group). A pid that is not there is not an error.
pub fn kill_one(pid: u32) -> io::Result<()> {
    imp::signal_one(pid, None)
}

#[cfg(unix)]
mod imp {
    use super::Presence;
    use rustix::io::Errno;
    use rustix::process::{Pid, Signal};

    pub(super) use super::look::{boot_secs, carries, command, group_members, mark};

    fn pid_of(pid: u32) -> Option<Pid> {
        i32::try_from(pid).ok().and_then(Pid::from_raw)
    }

    pub(super) fn presence(pid: u32, group: bool) -> Presence {
        let Some(pid) = pid_of(pid) else {
            return Presence::Gone;
        };
        let probe = if group {
            rustix::process::test_kill_process_group(pid)
        } else {
            rustix::process::test_kill_process(pid)
        };
        match probe {
            Ok(()) => Presence::Here,
            Err(Errno::PERM) => Presence::NotOurs,
            Err(_) => Presence::Gone,
        }
    }

    pub(super) fn signal_one(pid: u32, ask: Option<crate::process::Ask>) -> std::io::Result<()> {
        let Some(pid) = pid_of(pid) else {
            return Ok(());
        };
        let sig = match ask {
            Some(crate::process::Ask::Terminate) => Signal::TERM,
            Some(crate::process::Ask::Interrupt) => Signal::INT,
            None => Signal::KILL,
        };
        match rustix::process::kill_process(pid, sig) {
            Ok(()) | Err(Errno::SRCH) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Presence;

    // A dead daemon's Job objects ended every tree it started: there is nothing to prove and nothing to signal.
    pub(super) fn presence(_pid: u32, _group: bool) -> Presence {
        Presence::Gone
    }

    pub(super) fn mark(_pid: u32) -> Option<String> {
        None
    }

    pub(super) fn boot_secs() -> Option<u64> {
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

    pub(super) fn signal_one(_pid: u32, _ask: Option<crate::process::Ask>) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

/// Linux reads `/proc`: no process is started to look.
#[cfg(target_os = "linux")]
mod look {
    /// The fields of `/proc/<pid>/stat` after the name: the name is in brackets and may hold spaces and brackets, so
    /// the fields are counted from the last `)`. Index 0 is the state, 2 the group, 19 the start in ticks.
    fn stat(pid: u32) -> Option<Vec<String>> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let after = stat.rsplit_once(')')?.1;
        Some(after.split_whitespace().map(str::to_owned).collect())
    }

    pub(crate) fn mark(pid: u32) -> Option<String> {
        let ticks = stat(pid)?.get(19)?.clone();
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Some(format!("{}:{ticks}", boot.trim()))
    }

    pub(crate) fn boot_secs() -> Option<u64> {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        stat.lines()
            .find_map(|l| l.strip_prefix("btime "))?
            .trim()
            .parse()
            .ok()
    }

    pub(crate) fn group_members(pgid: u32) -> std::io::Result<Vec<u32>> {
        let mut out = Vec::new();
        for e in std::fs::read_dir("/proc")?.flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Some(f) = stat(pid) else { continue };
            let dead = f.first().is_some_and(|s| s == "Z" || s == "X");
            if !dead && f.get(2).and_then(|g| g.parse().ok()) == Some(pgid) {
                out.push(pid);
            }
        }
        Ok(out)
    }

    pub(crate) fn carries(pid: u32, entry: &str) -> Option<bool> {
        let env = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        Some(env.split(|b| *b == 0).any(|e| e == entry.as_bytes()))
    }

    pub(crate) fn command(pid: u32) -> Option<String> {
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let args: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|a| !a.is_empty())
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect();
        Some(args.join(" "))
    }
}

/// macOS asks `ps`, which reads what the kernel keeps for each process.
#[cfg(target_os = "macos")]
mod look {
    /// `ps`, printing times one way whatever this process's own language and zone are: a mark written by one
    /// daemon is compared with one read by the next.
    fn ps(args: &[&str]) -> Option<String> {
        let out = std::process::Command::new("/bin/ps")
            .args(args)
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        // `ps -p` of a pid that is gone exits 1 with nothing printed: that is an answer, not a failed look.
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// The start as `ps` prints it (`Tue Dec 23 04:01:10 2026`): kept by the kernel from the spawn.
    pub(crate) fn mark(pid: u32) -> Option<String> {
        let said = ps(&["-o", "lstart=", "-p", &pid.to_string()])?;
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        (!said.is_empty()).then_some(said)
    }

    /// `kern.boottime` reads `{ sec = 1766441000, usec = 0 } Tue Dec 23 …`.
    pub(crate) fn boot_secs() -> Option<u64> {
        let out = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.boottime"])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let after = said.split_once("sec = ")?.1;
        after.split([',', ' ']).next()?.parse().ok()
    }

    pub(crate) fn group_members(pgid: u32) -> std::io::Result<Vec<u32>> {
        let said = ps(&["-axo", "pid=,pgid=,state="])
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| std::io::Error::other("ps listed nothing"))?;
        Ok(members_in(&said, pgid))
    }

    /// The pids of `ps -axo pid=,pgid=,state=` whose group is `pgid` and whose state is not a zombie's.
    pub(super) fn members_in(said: &str, pgid: u32) -> Vec<u32> {
        said.lines()
            .filter_map(|l| {
                let mut f = l.split_whitespace();
                let (pid, group, state) = (f.next()?, f.next()?, f.next().unwrap_or(""));
                let live = !state.starts_with('Z');
                (live && group.parse() == Ok(pgid))
                    .then(|| pid.parse().ok())
                    .flatten()
            })
            .collect()
    }

    pub(crate) fn command(pid: u32) -> Option<String> {
        ps(&["-ww", "-o", "command=", "-p", &pid.to_string()]).map(|s| s.trim().to_owned())
    }

    /// `ps -E` prints a process's environment after its command, for this user's processes only.
    pub(crate) fn carries(pid: u32, entry: &str) -> Option<bool> {
        let said = ps(&["-E", "-ww", "-o", "command=", "-p", &pid.to_string()])?;
        Some(said.split_whitespace().any(|w| w == entry))
    }
}

/// Elsewhere nothing can be looked up, so nothing is ever proven.
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
mod look {
    pub(crate) fn mark(_pid: u32) -> Option<String> {
        None
    }

    pub(crate) fn boot_secs() -> Option<u64> {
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

    #[cfg(target_os = "macos")]
    #[test]
    fn a_zombie_is_not_a_member() {
        let said = "  10    10 S\n  11    10 Z\n  12    12 S+\n 13 10 Ss\n";
        assert_eq!(super::look::members_in(said, 10), vec![10, 13]);
    }
}
