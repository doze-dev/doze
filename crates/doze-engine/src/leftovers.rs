//! The sweep that stops what a previous daemon left behind. On Linux and Windows the system already takes a tree's
//! leader down with the daemon (PDEATHSIG, the Job object); macOS has neither, so a daemon that was killed leaves its
//! engines, and the next one stops them by their records ([`crate::pidfile`]) before it starts anything.
//!
//! A record is only a number on disk, and it outlives a power loss. The sweep therefore signals nothing it cannot
//! prove is the recorded tree, and proof is never "something is alive at that number":
//!
//! - **The leader** is the recorded process when its mark is the recorded mark ([`doze_os::identity::mark`]: kept by
//!   the system from the process's start, moved by no clock step). A record an older doze wrote has no mark, only
//!   its start in seconds, and is compared by that. Its group is then signalled: a group's id is its leader's pid,
//!   and the system gives that number to nobody while the group has a member.
//! - **With the leader gone**, a member of the group it led is signalled only when its environment carries the
//!   record's token, one process at a time and never the group. A record with no token proves no member.
//! - **Nothing is ours** when the record was written before the machine started, when the pid is another user's,
//!   or when a look failed.
//!
//! What cannot be proven is left running and its record kept: one line names the pids so a person can look. A
//! record is removed only when nothing is alive under it, or when its pid is proven to be another process.
//!
//! A proven leftover is asked to stop the way its plan said (SIGINT or SIGTERM) and waited for until it has gone,
//! which for most is at once; one still there when its grace ends is proven again and only then killed. A data
//! store that writes its data on the way out (valkey's snapshot) therefore keeps it.

use crate::pidfile::{Read, forget, read};
use doze_os::identity::{self, Presence};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// A leftover the sweep stopped: its pid, and whether it had to be killed because its grace ran out. `killed` is
/// said only of a kill that was delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swept {
    pub pid: u32,
    pub killed: bool,
}

/// What the system says about a record's process, looked up once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The record was written before the machine started.
    pub before_boot: bool,
    /// The recorded pid.
    pub leader: Presence,
    /// The mark of whatever has the recorded pid now; `None` when it could not be read.
    pub mark: Option<String>,
    /// When whatever has the recorded pid started, in Unix seconds; `None` when it could not be read.
    pub started: Option<u64>,
    /// Whether whatever has the recorded pid carries the record's token.
    pub leader_carries: Option<bool>,
    /// The process group whose id is the recorded pid.
    pub group: Presence,
    /// That group's members and whether each carries the record's token; `None` when the look failed.
    pub members: Option<Vec<(u32, Option<bool>)>>,
}

/// What may be done about a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Nothing of the recorded tree is left, or its pid is proven another process: the record goes, nothing is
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

/// How far a process's start may be from its recorded spawn, for a record with no mark (seconds: `ps` and `/proc`
/// round).
const SAME_START: u64 = 5;

/// The rule, over what was seen. It never answers [`Verdict::Leader`] or [`Verdict::Members`] on an inference.
pub(crate) fn judge(rec: &Read, seen: &Seen) -> Verdict {
    if !seen.before_boot {
        return judge_seen(rec, seen);
    }
    // Nothing recorded before the machine started is signalled. With no mark, whatever has the number now started
    // after the record was written, and the record goes. With one, the clocks disagree with the proof (they may
    // have been stepped): the record goes only as it would have anyway, and nothing is touched.
    if rec.mark.is_none() {
        return Verdict::Gone;
    }
    match judge_seen(rec, seen) {
        Verdict::Leader => Verdict::Unproven(vec![rec.pid]),
        Verdict::Members(pids) => Verdict::Unproven(pids),
        other => other,
    }
}

fn judge_seen(rec: &Read, seen: &Seen) -> Verdict {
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
        // The mark could not be read this time: the token is the other proof.
        (Some(_), None) if rec.token.is_some() && seen.leader_carries == Some(true) => {
            Verdict::Leader
        }
        (Some(_), None) => Verdict::Unproven(vec![rec.pid]),
        (None, _) => match (rec.spawned, seen.started) {
            (Some(was), Some(is)) if was.abs_diff(is) <= SAME_START => Verdict::Leader,
            // A start that differs is not proof of another process (where it is worked out from the boot time, a
            // step of the clock moves it); its start could not be read; or the record holds the pid alone. Nothing
            // proves it either way: it is left alone and its record stays.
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

/// Looks `rec` up. `written` is when its file was (Unix seconds), `boot` when the machine started.
fn look(rec: &Read, written: Option<u64>, boot: Option<u64>) -> Seen {
    let leader = identity::presence(rec.pid);
    let group = identity::group_presence(rec.pid);
    let here = leader == Presence::Here;
    let token = rec.token.as_deref().unwrap_or_default();
    let mark = here.then(|| identity::mark(rec.pid)).flatten();
    // Only a record without a mark is compared by its start, and only an unreadable mark needs the token.
    let started = (here && rec.mark.is_none())
        .then(|| doze_os::process::started_at(rec.pid))
        .flatten()
        .map(secs);
    let leader_carries = (here && rec.mark.is_some() && mark.is_none())
        .then(|| identity::carries(rec.pid, token))
        .flatten();
    let members: Option<Vec<(u32, Option<bool>)>> = (leader == Presence::Gone
        && group != Presence::Gone)
        .then(|| identity::group_members(rec.pid).ok())
        .flatten()
        .map(|pids| {
            pids.into_iter()
                .map(|pid| (pid, identity::carries(pid, token)))
                .collect()
        });
    // A group whose members have all exited and wait to be reaped answers as another user's would: with no live
    // member it is gone.
    let group = match (&members, group) {
        (Some(none), Presence::NotOurs) if none.is_empty() => Presence::Gone,
        _ => group,
    };
    Seen {
        before_boot: matches!((written, boot), (Some(written), Some(boot)) if written < boot),
        leader,
        mark,
        started,
        leader_carries,
        group,
        members,
    }
}

/// A record whose process was proven and asked to stop.
struct Asked {
    file: PathBuf,
    rec: Read,
    /// Who was asked: the leader's group, or these members.
    whom: Verdict,
}

/// How often the sweep looks whether a leftover has gone.
const LOOK: Duration = Duration::from_millis(50);

/// How long a delivered kill is given to show before the sweep moves on (its record then stays for the next one).
const KILL_SHOWS: Duration = Duration::from_secs(2);

/// How often it says that it is still waiting. Whoever started a daemon gives up on one that writes nothing for
/// ten seconds, so this is well inside that.
pub const SAY_EVERY: Duration = Duration::from_secs(3);

/// Stops every recorded process that is proven to be the recorded one (see the module docs): each is asked the way
/// its record says, all at once, and waited for; one still there when its grace ends is proven again and killed. A
/// record goes only once nothing is left under it. Returns what it stopped. It blocks until the slowest leftover has
/// gone, at most the longest grace, and tells `say` what it is waiting for before it asks and every few seconds
/// after, so whoever watches this process sees that it is at work.
pub fn sweep(run_dir: &Path, say: &mut dyn FnMut(String)) -> Vec<Swept> {
    let (records, folders) = records_in(run_dir, true);
    let boot = identity::boot_secs();
    let (mut pending, mut unproven) = (Vec::new(), Vec::new());
    for (file, rec) in records {
        let written = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        match judge(&rec, &look(&rec, written.map(secs), boot)) {
            Verdict::Gone => forget(&file, rec.pid),
            Verdict::Unproven(pids) => unproven.extend(pids),
            whom => pending.push(Asked { file, rec, whom }),
        }
    }
    if !pending.is_empty() {
        let longest = pending
            .iter()
            .map(|a| a.rec.grace)
            .max()
            .unwrap_or_default();
        say(format!(
            "stopping {} a stopped daemon left behind (pid {}), waiting up to {}s for each to finish",
            count(pending.len()),
            pids_of(pending.iter().map(|a| a.rec.pid)),
            longest.as_secs()
        ));
    }
    pending.retain(|a| ask(a, &mut unproven));
    let swept = wait(pending, &mut unproven, say);
    if !unproven.is_empty() {
        unproven.sort_unstable();
        unproven.dedup();
        say(format!(
            "pid {0} may be left from a stopped daemon of this stack, but that could not be proven, so doze has \
             not touched it: look with `ps -p {0}`, and stop it yourself if it is this stack's",
            pids_of(unproven.into_iter())
        ));
    }
    for f in folders {
        let _ = std::fs::remove_dir(f);
    }
    swept
}

/// The pids a [`sweep`] of `run_dir` would ask to stop now. It signals nothing and removes no record.
pub fn would_stop(run_dir: &Path) -> Vec<u32> {
    let boot = identity::boot_secs();
    let mut out = Vec::new();
    for (file, rec) in records_in(run_dir, false).0 {
        let written = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        match judge(&rec, &look(&rec, written.map(secs), boot)) {
            Verdict::Leader => out.push(rec.pid),
            Verdict::Members(pids) => out.extend(pids),
            Verdict::Gone | Verdict::Unproven(_) => {}
        }
    }
    out
}

fn count(n: usize) -> String {
    match n {
        1 => "1 process".to_owned(),
        n => format!("{n} processes"),
    }
}

fn pids_of(pids: impl Iterator<Item = u32>) -> String {
    pids.map(|p| p.to_string()).collect::<Vec<_>>().join(",")
}

/// Asks `a`. One that could not be asked is not waited for: its pids are named and its record stays.
fn ask(a: &Asked, unproven: &mut Vec<u32>) -> bool {
    let failed: Vec<u32> = match &a.whom {
        Verdict::Leader => doze_os::process::ask_recorded(a.rec.pid, a.rec.ask)
            .err()
            .map(|_| a.rec.pid)
            .into_iter()
            .collect(),
        Verdict::Members(pids) => pids
            .iter()
            .filter(|p| identity::ask_one(**p, a.rec.ask).is_err())
            .copied()
            .collect(),
        Verdict::Gone | Verdict::Unproven(_) => Vec::new(),
    };
    if !failed.is_empty() {
        tracing::warn!("could not ask the leftover pid {failed:?} to stop");
        unproven.extend(&failed);
    }
    failed.is_empty()
}

/// Waits for everything asked, by its exit; at the end of its grace each is settled by [`at_grace`].
fn wait(
    mut pending: Vec<Asked>,
    unproven: &mut Vec<u32>,
    say: &mut dyn FnMut(String),
) -> Vec<Swept> {
    let asked = Instant::now();
    let mut said = Instant::now();
    let mut swept = Vec::new();
    while !pending.is_empty() {
        pending.retain(|a| {
            if has_gone(a) {
                tracing::info!(
                    "a process a previous run left (pid {}) stopped when asked",
                    a.rec.pid
                );
                swept.push(Swept {
                    pid: a.rec.pid,
                    killed: false,
                });
            } else if asked.elapsed() < a.rec.grace {
                return true;
            } else {
                swept.extend(at_grace(a, unproven));
            }
            forget_if_empty(a);
            false
        });
        if pending.is_empty() {
            break;
        }
        if said.elapsed() >= SAY_EVERY {
            said = Instant::now();
            say(format!(
                "still waiting for pid {} to stop ({}s so far)",
                pids_of(pending.iter().map(|a| a.rec.pid)),
                asked.elapsed().as_secs()
            ));
        }
        std::thread::sleep(LOOK);
    }
    swept
}

/// Whether everything that was asked has gone. Another user's process is not waited for: it was never asked.
fn has_gone(a: &Asked) -> bool {
    match &a.whom {
        Verdict::Members(pids) => pids
            .iter()
            .all(|p| identity::presence(*p) != Presence::Here),
        _ => {
            identity::presence(a.rec.pid) != Presence::Here
                && identity::group_presence(a.rec.pid) != Presence::Here
        }
    }
}

/// The record goes once nothing is alive under it; while something is (a member that was never proven), it stays.
/// A process that has exited and not yet been reaped still answers for a moment, and a group of only such ones
/// answers as another user's does: the look is repeated for a short while before the record is kept.
fn forget_if_empty(a: &Asked) {
    let looked = Instant::now();
    loop {
        let (leader, group) = (
            identity::presence(a.rec.pid),
            identity::group_presence(a.rec.pid),
        );
        if leader == Presence::Gone && group == Presence::Gone {
            forget(&a.file, a.rec.pid);
            return;
        }
        if looked.elapsed() >= KILL_SHOWS {
            return;
        }
        std::thread::sleep(LOOK);
    }
}

/// The end of a grace: the leftover is looked up again, since its pid may have changed hands while it was waited
/// for, and only what is proven now is killed. Says what was stopped; nothing when the kill was not delivered or
/// nothing could be proven (the pids are named, the record stays).
fn at_grace(a: &Asked, unproven: &mut Vec<u32>) -> Option<Swept> {
    let (pid, grace) = (a.rec.pid, a.rec.grace.as_secs_f64());
    let written = std::fs::metadata(&a.file).and_then(|m| m.modified()).ok();
    let seen = look(&a.rec, written.map(secs), identity::boot_secs());
    let killed = match judge(&a.rec, &seen) {
        Verdict::Gone => {
            return Some(Swept { pid, killed: false });
        }
        Verdict::Unproven(pids) => {
            unproven.extend(pids);
            return None;
        }
        Verdict::Leader => doze_os::process::kill_recorded(pid),
        Verdict::Members(pids) => pids.iter().try_for_each(|p| identity::kill_one(*p)),
    };
    match killed {
        Ok(()) => {
            // A kill is delivered at once and takes a moment to show: the record goes only once it has.
            let sent = Instant::now();
            while !has_gone(a) && sent.elapsed() < KILL_SHOWS {
                std::thread::sleep(LOOK);
            }
            tracing::warn!(
                "a process a previous run left (pid {pid}) did not stop within {grace:.1}s of being asked; it \
                 was killed"
            );
            Some(Swept { pid, killed: true })
        }
        Err(err) => {
            tracing::warn!("could not kill the leftover pid {pid}: {err}");
            unproven.push(pid);
            None
        }
    }
}

/// The records under `run_dir`, and the per-instance folders to remove once empty. On a system that needs no sweep
/// there are none. With `tidy`, a file that holds no record is removed.
fn records_in(run_dir: &Path, tidy: bool) -> (Vec<(PathBuf, Read)>, Vec<PathBuf>) {
    let (mut found, mut folders) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(run_dir) else {
        return (found, folders);
    };
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        if !file.starts_with("backend-") {
            continue;
        }
        if file.ends_with(".pids") && e.path().is_dir() {
            if let Ok(inner) = std::fs::read_dir(e.path()) {
                found.extend(inner.flatten().filter_map(|i| record(&i.path(), tidy)));
            }
            folders.push(e.path());
        } else if file.ends_with(".pid") {
            found.extend(record(&e.path(), tidy));
        }
    }
    (found, folders)
}

/// The record in `file`. A file that holds none is removed; so is every record where the system already ended a
/// dead daemon's trees itself (Windows), since a pid alive there is someone else's.
fn record(file: &Path, tidy: bool) -> Option<(PathBuf, Read)> {
    if file.is_dir() || file.extension().is_none_or(|x| x != "pid") {
        return None;
    }
    let rec = read(file).filter(|_| doze_os::process::sweep_needed());
    if rec.is_none() && tidy {
        let _ = std::fs::remove_file(file);
    }
    rec.map(|rec| (file.into(), rec))
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
