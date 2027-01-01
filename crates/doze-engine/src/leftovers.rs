//! The sweep that stops what a previous daemon left behind. On Linux and Windows the system already takes a tree's
//! leader down with the daemon (PDEATHSIG, the Job object); macOS has neither, so a daemon that was killed leaves its
//! engines, and the next one stops them by their records ([`crate::pidfile`]) before it starts anything.
//!
//! A record is only a number on disk, and it outlives a power loss. The sweep therefore signals nothing it cannot
//! prove is the recorded tree, and proof is never "something is alive at that number":
//!
//! - **The leader** is the recorded process when its mark is the recorded mark ([`doze_os::identity::mark`]: kept by
//!   the system from the process's start, of one boot, moved by no clock step). A mark that cannot be read proves
//!   nothing. A record an older doze wrote has no mark, only its start in seconds: it is compared by that, and
//!   never taken for ours when it was written before the machine started. The leader's group is then signalled: a
//!   group's id is its leader's pid, and the system gives that number to nobody while the group has a member.
//! - **With the leader gone**, a member of the group it led is signalled only when its environment carries the
//!   record's token, read again at the moment of the signal, one process at a time and never the group. A record
//!   with no token proves no member.
//! - **Nothing is ours** when the pid is another user's, or when a look failed.
//!
//! What cannot be proven is left running and its record kept: one line names the instance and the pids so a person
//! can look. A record is removed only when nothing is running under it, or when its pid is proven to be another
//! process.
//!
//! A proven leftover is asked to stop the way its plan said (SIGINT or SIGTERM) and waited for until it has gone,
//! which for most is at once; one still there when its grace ends is proven again and only then killed. A data
//! store that writes its data on the way out (valkey's snapshot) therefore keeps it.

use crate::pidfile::{Read, forget, read};
use doze_os::identity::{self, Presence};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[path = "leftovers_sweep.rs"]
mod sweeping;
pub use sweeping::{SAY_EVERY, Sweep, kill, sweep};

/// A leftover the sweep stopped: the pid that was signalled, and whether it had to be killed because its grace ran
/// out. `killed` is said only of a kill that was delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swept {
    pub pid: u32,
    pub killed: bool,
}

/// What the system says about a record's process, looked up once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The record's file was written before the machine started, by the wall clock. Read only for a record with
    /// no mark: a mark is of one boot already, and a step of the clock moves this.
    pub before_boot: bool,
    /// The recorded pid.
    pub leader: Presence,
    /// The mark of whatever has the recorded pid now; `None` when it could not be read.
    pub mark: Option<String>,
    /// When whatever has the recorded pid started, in Unix seconds; `None` when it could not be read.
    pub started: Option<u64>,
    /// The process group whose id is the recorded pid.
    pub group: Presence,
    /// That group's live members and whether each carries the record's token; `None` when the look failed.
    pub members: Option<Vec<(u32, Option<bool>)>>,
}

/// What may be done about a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Nothing of the recorded tree is running, or its pid is proven another process: the record goes, nothing is
    /// signalled.
    Gone,
    /// The recorded pid is the recorded process: the group it leads is asked.
    Leader,
    /// The leader is gone and these members carry the tree's token: each is asked, alone.
    Members(Vec<u32>),
    /// Something is alive there that cannot be proven ours: nothing is signalled, the record stays, these pids are
    /// named.
    Unproven(Vec<u32>),
}

/// How far a process's start may be from its recorded spawn, for a record with no mark (seconds: `/proc` rounds).
const SAME_START: u64 = 5;

/// The rule, over what was seen. It never answers [`Verdict::Leader`] or [`Verdict::Members`] on an inference, and
/// never [`Verdict::Gone`] while something that may be the tree is alive.
pub(crate) fn judge(rec: &Read, seen: &Seen) -> Verdict {
    match (seen.leader, seen.group) {
        (Presence::Here, _) => judge_leader(rec, seen),
        // Another user's process has the number, so no group of ours has it as its id.
        (Presence::NotOurs, _) | (Presence::Gone, Presence::Gone) => Verdict::Gone,
        (Presence::Gone, Presence::NotOurs) => Verdict::Unproven(named(rec, seen)),
        (Presence::Gone, Presence::Here) => judge_members(rec, seen),
    }
}

fn judge_leader(rec: &Read, seen: &Seen) -> Verdict {
    match (&rec.mark, &seen.mark) {
        (Some(was), Some(is)) if was == is => Verdict::Leader,
        (Some(_), Some(_)) => Verdict::Gone,
        // The mark could not be read. That the pid's holder carries the token would prove it is of the tree, not
        // that it leads the group that would be signalled: nothing is.
        (Some(_), None) => Verdict::Unproven(vec![rec.pid]),
        (None, _) => match (rec.spawned, seen.started) {
            (Some(was), Some(is)) if was.abs_diff(is) <= SAME_START && !seen.before_boot => {
                Verdict::Leader
            }
            // Written before the machine started; a start that differs (where it is worked out from the boot
            // time, a step of the clock moves it); a start that could not be read; or the pid alone. Nothing
            // proves it either way: it is left alone, named, and its record stays.
            _ => Verdict::Unproven(vec![rec.pid]),
        },
    }
}

fn judge_members(rec: &Read, seen: &Seen) -> Verdict {
    let proven: Vec<u32> = match (&rec.token, &seen.members) {
        (Some(_), Some(members)) => members
            .iter()
            .filter(|(_, carries)| *carries == Some(true))
            .map(|(pid, _)| *pid)
            .collect(),
        _ => Vec::new(),
    };
    if proven.is_empty() {
        Verdict::Unproven(named(rec, seen))
    } else {
        Verdict::Members(proven)
    }
}

/// The pids to name for a group that cannot be proven: its members, or the recorded pid when they are not known.
fn named(rec: &Read, seen: &Seen) -> Vec<u32> {
    match &seen.members {
        Some(members) if !members.is_empty() => members.iter().map(|(pid, _)| *pid).collect(),
        _ => vec![rec.pid],
    }
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A record found under a run folder.
#[derive(Debug)]
pub(crate) struct Found {
    pub(crate) file: PathBuf,
    /// The instance it is of, from its file's name.
    pub(crate) instance: String,
    pub(crate) rec: Read,
}

impl Found {
    /// What may be done about it now.
    pub(crate) fn verdict(&self) -> Verdict {
        let written = std::fs::metadata(&self.file)
            .and_then(|m| m.modified())
            .ok();
        judge(
            &self.rec,
            &look(&self.rec, written.map(secs), identity::boot_secs()),
        )
    }
}

/// Looks `rec` up. `written` is when its file was (Unix seconds), `boot` when the machine started.
fn look(rec: &Read, written: Option<u64>, boot: Option<u64>) -> Seen {
    let leader = identity::presence(rec.pid);
    let group = identity::group_presence(rec.pid);
    let here = leader == Presence::Here;
    let token = rec.token.as_deref().unwrap_or_default();
    let mark = here.then(|| identity::mark(rec.pid)).flatten();
    // Only a record without a mark is compared by its start.
    let started = (here && rec.mark.is_none())
        .then(|| doze_os::process::started_at(rec.pid))
        .flatten()
        .map(secs);
    let members: Option<Vec<(u32, Option<bool>)>> = (leader == Presence::Gone
        && group != Presence::Gone)
        .then(|| identity::group_members(rec.pid).ok())
        .flatten()
        .map(|pids| {
            pids.into_iter()
                .map(|pid| (pid, identity::carries(pid, token)))
                .collect()
        });
    // A group whose members have all exited and only wait to be reaped still answers (as ours on Linux, as
    // another user's on macOS): with no live member nothing is running, and it is gone.
    let group = match &members {
        Some(none) if none.is_empty() => Presence::Gone,
        _ => group,
    };
    Seen {
        before_boot: matches!((written, boot), (Some(written), Some(boot)) if written < boot),
        leader,
        mark,
        started,
        group,
        members,
    }
}

/// The pids a [`sweep`] of `run_dir` would ask to stop now, each with the instance it is of. It signals nothing and
/// removes no record.
pub fn would_stop(run_dir: &Path) -> Vec<(String, u32)> {
    // Elsewhere the system ended them with their daemon.
    match doze_os::process::sweep_needed() {
        true => running(run_dir),
        false => Vec::new(),
    }
}

/// The processes that the records in `run_dir` name and that run, proven to be those, each with the instance it is of: of a
/// daemon that lives, too. It signals nothing and removes no record.
pub fn running(run_dir: &Path) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for found in records_in(run_dir).found {
        let pids = match found.verdict() {
            Verdict::Leader => vec![found.rec.pid],
            Verdict::Members(pids) => pids,
            Verdict::Gone | Verdict::Unproven(_) => continue,
        };
        out.extend(pids.into_iter().map(|pid| (found.instance.clone(), pid)));
    }
    out
}

/// The instances that the records in `run_dir` name, whether they run or not: a daemon that ends in order leaves none.
#[must_use]
pub fn recorded(run_dir: &Path) -> std::collections::BTreeSet<String> {
    let all = records_in(run_dir);
    let read = all.found.into_iter().map(|f| f.instance);
    read.chain(all.unread.into_iter().map(|(_, instance)| instance))
        .collect()
}

/// The pids that the records in `run_dir` name and that are not proven gone, those that cannot be proven ours too, each with
/// the instance it is of. It signals nothing and removes no record.
pub fn still_there(run_dir: &Path) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    // Elsewhere the system ended them with their daemon.
    if !doze_os::process::sweep_needed() {
        return out;
    }
    for found in records_in(run_dir).found {
        let pids = match found.verdict() {
            Verdict::Gone => continue,
            Verdict::Leader => vec![found.rec.pid],
            Verdict::Members(pids) | Verdict::Unproven(pids) => pids,
        };
        out.extend(pids.into_iter().map(|pid| (found.instance.clone(), pid)));
    }
    out
}

/// Why nothing of `instance` may start: a record of what a stopped daemon ran of it does not read. Which process that is
/// cannot be told, so the sweep stopped none, and a second one on the same data is what ruins it.
pub(crate) fn unknown(run_dir: &Path, instance: &str) -> Option<String> {
    if !doze_os::process::sweep_needed() {
        return None;
    }
    let unread = records_in(run_dir).unread;
    let of = |(file, of): &(PathBuf, String)| of == instance && !before_boot(file);
    let file = unread.into_iter().find(of)?.0;
    Some(format!(
        "what a stopped daemon ran of it may still run on the same data: {0} should say which process that is, and does not \
         read. Look with `ps -ax`, stop it if it is there, then delete {0}",
        file.display()
    ))
}

/// What is under a run folder.
#[derive(Debug, Default)]
pub(crate) struct Records {
    pub(crate) found: Vec<Found>,
    /// Those that do not read, with the instance each is of.
    pub(crate) unread: Vec<(PathBuf, String)>,
    /// The per-instance folders, to remove once empty.
    pub(crate) folders: Vec<PathBuf>,
}

impl Records {
    fn add(&mut self, file: PathBuf, instance: &str) {
        if file.is_dir() || file.extension().is_none_or(|x| x != "pid") {
            return;
        }
        match read(&file) {
            Some(rec) => self.found.push(Found {
                file,
                instance: instance.to_owned(),
                rec,
            }),
            None => self.unread.push((file, instance.to_owned())),
        }
    }
}

/// The records under `run_dir`. It removes none.
pub(crate) fn records_in(run_dir: &Path) -> Records {
    let mut all = Records::default();
    let Ok(entries) = std::fs::read_dir(run_dir) else {
        return all;
    };
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let Some(named) = file.strip_prefix("backend-") else {
            continue;
        };
        if let Some(instance) = named.strip_suffix(".pids").filter(|_| e.path().is_dir()) {
            if let Ok(inner) = std::fs::read_dir(e.path()) {
                inner.flatten().for_each(|i| all.add(i.path(), instance));
            }
            all.folders.push(e.path());
        } else if let Some(instance) = named.strip_suffix(".pid") {
            all.add(e.path(), instance);
        }
    }
    all
}

/// Whether `file` was written before the machine started, by the wall clock: whatever ran then does not now.
pub(crate) fn before_boot(file: &Path) -> bool {
    let written = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    matches!((written.map(secs), identity::boot_secs()), (Some(w), Some(boot)) if w < boot)
}

/// Removes `found`'s record.
pub(crate) fn forget_record(found: &Found) {
    forget(&found.file, found.rec.pid);
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
