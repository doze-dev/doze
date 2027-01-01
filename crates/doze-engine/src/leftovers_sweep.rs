//! The sweep itself: what is proven ([`super::judge`]) is asked to stop, waited for, and killed at the end of its
//! grace, what holds another before that ([`Holds`]), as a daemon that ends in order does. Every record moves through its own stages in one loop that looks every 50 ms and sleeps nowhere else, so
//! however many leftovers there are, whoever watches hears from the sweep every few seconds.

use super::{Found, Records, Swept, Verdict, before_boot, forget_record, records_in};
use crate::graph::Holds;
use doze_order::Order;
use doze_os::identity::{self, Presence};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the sweep looks at what it waits for.
const LOOK: Duration = Duration::from_millis(50);

/// How long a delivered kill is given to show, and a group to empty, before the record is looked at again whole.
const SHOWS: Duration = Duration::from_secs(2);

/// How often it says that it is still waiting. Whoever started a daemon gives up on one that writes nothing for
/// ten seconds, so this is well inside that.
pub const SAY_EVERY: Duration = Duration::from_secs(3);

/// How many sweeps name a process whose record holds nothing to prove it with (no mark: a record of an older doze)
/// before the record is forgotten. Such a record can never be proven, so without an end it would be named at
/// every start for as long as anything has its pid.
const NAMED_TIMES: usize = 3;

/// Where one record is on its way out.
enum Stage {
    /// Asked to stop; waited for until its grace ends.
    Asked,
    /// Its grace ended and these pids were killed; the kill is given a moment to show.
    Killed { at: Instant, pids: Vec<u32> },
    /// What was signalled has gone; the record goes once nothing runs under it.
    Emptying { since: Instant },
}

/// A record whose process was proven.
struct Job {
    found: Found,
    /// Who was signalled: `None` for the leader's group, else these members, each alone.
    members: Option<Vec<u32>>,
    stage: Stage,
    /// The group outlived its leader once already and its members were taken up: not a second time.
    taken_up: bool,
}

impl Job {
    /// The pids that were signalled.
    fn pids(&self) -> Vec<u32> {
        self.members
            .clone()
            .unwrap_or_else(|| vec![self.found.rec.pid])
    }

    /// Whether everything that was signalled has gone.
    fn has_gone(&self) -> bool {
        match &self.members {
            Some(pids) => pids
                .iter()
                .all(|p| identity::presence(*p) != Presence::Here),
            None => led_group_has_gone(self.found.rec.pid),
        }
    }
}

/// Whether `pid`, which was signalled as the leader of its group, has gone with that.
fn led_group_has_gone(pid: u32) -> bool {
    identity::presence(pid) != Presence::Here
        && (identity::group_presence(pid) != Presence::Here || nothing_runs_in(pid))
}

/// Whether no live process is in group `pgid`. A group whose members have all exited and only wait to be reaped
/// still answers a probe (on Linux as this user's): its members are listed, and with none alive nothing runs. A
/// group that cannot be listed, or is another user's, is not known to be empty.
fn nothing_runs_in(pgid: u32) -> bool {
    match identity::group_presence(pgid) {
        Presence::Gone => true,
        Presence::NotOurs => false,
        Presence::Here => identity::group_members(pgid).is_ok_and(|live| live.is_empty()),
    }
}

/// What the sweep has to tell a person at its end.
#[derive(Default)]
struct Notes {
    /// By instance: pids that are alive and could not be proven, and whether this is the last time they are named.
    unproven: BTreeMap<String, (Vec<u32>, bool)>,
    /// A proven process that could not be signalled: said as what happened.
    failed: Vec<String>,
    swept: Vec<Swept>,
}

impl Notes {
    /// Names `pids` as not proven. A record with no mark is counted each time, and forgotten once it has been
    /// named [`NAMED_TIMES`] times: nothing was ever signalled on its word, and nothing will be.
    fn unproven(&mut self, found: &Found, pids: Vec<u32>) {
        let last = found.rec.mark.is_none() && found.rec.named + 1 >= NAMED_TIMES;
        if last {
            forget_record(found);
        } else if found.rec.mark.is_none() {
            crate::pidfile::note_named(&found.file);
        }
        let named = self.unproven.entry(found.instance.clone()).or_default();
        named.0.extend(pids);
        named.1 |= last;
    }

    fn stopped(&mut self, pids: &[u32], killed: bool) {
        self.swept
            .extend(pids.iter().map(|pid| Swept { pid: *pid, killed }));
    }

    fn say(self, say: &mut dyn FnMut(String)) -> Vec<Swept> {
        for line in self.failed {
            say(line);
        }
        for (instance, (mut pids, last)) in self.unproven {
            pids.order();
            pids.dedup();
            let (listed, spaced) = (pids_of(&pids), pids_spaced(&pids));
            let after = match last {
                true => {
                    ". doze has said this before and will not say it again: it has forgotten the record"
                }
                false => "",
            };
            say(format!(
                "pid {listed} may be left from {instance:?} of a stopped daemon of this stack, but that could not \
                 be proven, so doze has not touched it. Look with `ps -p {listed}`: if it is from this stack, stop \
                 it with `kill {spaced}`; if it is not, there is nothing to do{after}"
            ));
        }
        self.swept
    }
}

fn count(n: usize) -> String {
    match n {
        1 => "1 process".to_owned(),
        n => format!("{n} processes"),
    }
}

fn pids_spaced(pids: &[u32]) -> String {
    pids_of(pids).replace(',', " ")
}

fn pids_of(pids: &[u32]) -> String {
    pids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Stops every recorded process that is proven to be the recorded one (see [`super`]): each is asked the way its
/// record says, once nothing that `holds` it is left, and waited for; one still there when its grace ends is proven again
/// and killed. A record goes only once nothing runs under it. Returns what it stopped, by the pids it signalled. It blocks
/// until the last leftover has gone, and tells `say` what it is waiting for before it asks and every few seconds after, so
/// whoever watches this process sees that it is at work.
pub fn sweep(run_dir: &Path, holds: &Holds, say: &mut dyn FnMut(String)) -> Vec<Swept> {
    let mut sweep = Sweep::begin(run_dir);
    loop {
        let left = sweep.left();
        if left.is_empty() {
            return sweep.end(say);
        }
        sweep.stop(&holds.next(&left), say);
    }
}

/// Kills what the records in `run_dir` prove to be of `instance`, without asking it to stop first: for a process that would
/// end, when asked, what goes on without it. Whether none of it is left. It blocks, for a moment.
pub fn kill(run_dir: &Path, instance: &str) -> bool {
    // Elsewhere the system ended them with their daemon.
    if !doze_os::process::sweep_needed() {
        return true;
    }
    let all = records_in(run_dir);
    if all.unread.iter().any(|(_, of)| of == instance) {
        return false;
    }
    let mut its = all.found.iter().filter(|f| f.instance == instance);
    its.all(|f| {
        let gone = match f.verdict() {
            Verdict::Gone => true,
            // What counts is that it is gone: on a Mac a member that just exited makes an error of it.
            Verdict::Leader => {
                let _ = doze_os::process::kill_recorded(f.rec.pid);
                is_gone_soon(f.rec.pid)
            }
            Verdict::Members(_) | Verdict::Unproven(_) => false,
        };
        if gone {
            forget_record(f);
        }
        gone
    })
}

/// Whether the group that `pid` led shows that it was killed.
fn is_gone_soon(pid: u32) -> bool {
    let since = Instant::now();
    loop {
        if led_group_has_gone(pid) {
            return true;
        }
        if since.elapsed() > SHOWS {
            return false;
        }
        std::thread::sleep(LOOK);
    }
}

/// A sweep whose caller says what stops when: it has more to stop beside it.
pub struct Sweep {
    found: Vec<Found>,
    folders: Vec<PathBuf>,
    notes: Notes,
}

impl std::fmt::Debug for Sweep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sweep").field("left", &self.left()).finish()
    }
}

impl Sweep {
    /// What the records in `run_dir` name. Nothing is asked yet.
    #[must_use]
    pub fn begin(run_dir: &Path) -> Sweep {
        let Records {
            mut found,
            mut unread,
            folders,
        } = records_in(run_dir);
        if !doze_os::process::sweep_needed() {
            // The system ended a dead daemon's trees itself: a pid alive there is someone else's.
            let files = found.drain(..).map(|f| f.file);
            for file in files.chain(unread.drain(..).map(|(file, _)| file)) {
                let _ = std::fs::remove_file(file);
            }
        }
        let mut notes = Notes::default();
        unread.retain(|(file, _)| !before_boot(file) || std::fs::remove_file(file).is_err());
        for (file, instance) in unread {
            notes.failed.push(format!(
                "what a stopped daemon of this stack ran as {instance:?} may still be running: {0} should say which process \
                 that is, and does not read. Look with `ps -ax`, stop it if it is there, then delete {0}. Until then it does not start",
                file.display()
            ));
        }
        Sweep {
            found,
            folders,
            notes,
        }
    }

    /// None gets longer than `most` to stop, whatever its plan gave it.
    pub fn at_most(&mut self, most: Duration) {
        for f in &mut self.found {
            f.rec.grace = f.rec.grace.min(most);
        }
    }

    /// The instances with a record that is still to be looked at.
    #[must_use]
    pub fn left(&self) -> BTreeSet<String> {
        self.found.iter().map(|f| f.instance.clone()).collect()
    }

    /// Stops what runs of the instances `of`, all at once, and waits until it has gone.
    pub fn stop(&mut self, of: &BTreeSet<String>, say: &mut dyn FnMut(String)) {
        let (now, later) = std::mem::take(&mut self.found)
            .into_iter()
            .partition(|f| of.contains(&f.instance));
        self.found = later;
        let mut jobs = judged(now, &mut self.notes);
        if !jobs.is_empty() {
            let pids: Vec<u32> = jobs.iter().flat_map(Job::pids).collect();
            let longest = jobs.iter().map(|j| j.found.rec.grace).max();
            say(format!(
                "stopping {} a stopped daemon left behind (pid {}), waiting up to {}s for each to finish",
                count(pids.len()),
                pids_of(&pids),
                longest.unwrap_or_default().as_secs()
            ));
        }
        jobs.retain_mut(|j| ask(j, &mut self.notes));
        wait(jobs, &mut self.notes, say);
    }

    /// Says what a person has to know of it; what it stopped.
    pub fn end(self, say: &mut dyn FnMut(String)) -> Vec<Swept> {
        let swept = self.notes.say(say);
        for f in self.folders {
            let _ = std::fs::remove_dir(f);
        }
        swept
    }
}

/// Those of `found` that are proven, each to be asked to stop.
fn judged(found: Vec<Found>, notes: &mut Notes) -> Vec<Job> {
    let mut jobs = Vec::new();
    for found in found {
        let members = match found.verdict() {
            Verdict::Gone => {
                forget_record(&found);
                continue;
            }
            Verdict::Unproven(pids) => {
                notes.unproven(&found, pids);
                continue;
            }
            Verdict::Leader => None,
            Verdict::Members(pids) => Some(pids),
        };
        jobs.push(Job {
            found,
            members,
            stage: Stage::Asked,
            taken_up: false,
        });
    }
    jobs
}

/// Asks `job`'s process to stop. `false` when nothing was asked: the record stays and what happened is noted.
fn ask(job: &mut Job, notes: &mut Notes) -> bool {
    let (rec, instance) = (&job.found.rec, &job.found.instance);
    let Some(pids) = &job.members else {
        return match doze_os::process::ask_recorded(rec.pid, rec.ask) {
            Ok(()) => true,
            Err(err) => {
                notes.failed.push(format!(
                    "pid {0} is left from {instance:?} of a stopped daemon and could not be asked to stop \
                     ({err}): stop it with `kill {0}`",
                    rec.pid
                ));
                false
            }
        };
    };
    let asked = signal_members(pids, job, None, notes);
    let any = !asked.is_empty();
    job.members = Some(asked);
    if !any {
        job.stage = Stage::Emptying {
            since: Instant::now(),
        };
    }
    true
}

/// Signals each of `pids` that carries the record's token now (asks, or with `kill` kills) and says which were
/// reached. One that has gone or no longer carries it is passed over; one the system refused is noted.
fn signal_members(pids: &[u32], job: &Job, kill: Option<()>, notes: &mut Notes) -> Vec<u32> {
    let (rec, instance) = (&job.found.rec, &job.found.instance);
    let token = rec.token.as_deref().unwrap_or_default();
    let how = kill.map_or(Some(rec.ask), |()| None);
    let mut reached = Vec::new();
    for pid in pids {
        match identity::signal_carrier(*pid, token, how) {
            Ok(true) => reached.push(*pid),
            Ok(false) => {}
            Err(err) => notes.failed.push(match kill {
                None => format!(
                    "pid {pid} is left from {instance:?} of a stopped daemon and could not be asked to stop \
                     ({err}): stop it with `kill {pid}`"
                ),
                Some(()) => could_not_kill(*pid, job, &err),
            }),
        }
    }
    reached
}

fn could_not_kill(pid: u32, job: &Job, err: &std::io::Error) -> String {
    format!(
        "pid {pid}, left from {:?} of a stopped daemon, did not stop within {}s of being asked and could not be \
         killed ({err}): stop it with `kill -9 {pid}`",
        job.found.instance,
        job.found.rec.grace.as_secs()
    )
}

/// Moves every job through its stages until none is left, looking every [`LOOK`] and saying every [`SAY_EVERY`]
/// what is still waited for.
fn wait(mut jobs: Vec<Job>, notes: &mut Notes, say: &mut dyn FnMut(String)) {
    let asked = Instant::now();
    let mut said = Instant::now();
    loop {
        jobs.retain_mut(|j| step(j, asked, notes));
        if jobs.is_empty() {
            return;
        }
        if said.elapsed() >= SAY_EVERY {
            said = Instant::now();
            let pids: Vec<u32> = jobs.iter().flat_map(Job::pids).collect();
            let what = match pids.is_empty() {
                true => "what a stopped daemon left".to_owned(),
                false => format!("pid {}", pids_of(&pids)),
            };
            say(format!(
                "still waiting for {what} to stop ({}s so far)",
                asked.elapsed().as_secs()
            ));
        }
        std::thread::sleep(LOOK);
    }
}

/// One look at `job`. `false` once there is nothing more to do about it. It never sleeps.
fn step(job: &mut Job, asked: Instant, notes: &mut Notes) -> bool {
    match &job.stage {
        Stage::Asked if job.has_gone() => {
            let pids = job.pids();
            if !pids.is_empty() {
                tracing::info!(
                    "a process a previous run left (pid {}) stopped when asked",
                    pids_of(&pids)
                );
            }
            notes.stopped(&pids, false);
            job.stage = Stage::Emptying {
                since: Instant::now(),
            };
            true
        }
        Stage::Asked if asked.elapsed() < job.found.rec.grace => true,
        Stage::Asked => at_grace(job, notes),
        Stage::Killed { at, pids } => {
            if job.has_gone() || at.elapsed() >= SHOWS {
                tracing::warn!(
                    "a process a previous run left (pid {}) did not stop within {:.1}s of being asked; it was \
                     killed",
                    pids_of(pids),
                    job.found.rec.grace.as_secs_f64()
                );
                notes.stopped(pids, true);
                job.stage = Stage::Emptying {
                    since: Instant::now(),
                };
            }
            true
        }
        Stage::Emptying { since } => emptying(job, *since, notes),
    }
}

/// The end of a grace: the leftover is proven again, since its pid may have changed hands while it was waited for,
/// and only what is proven now is killed.
fn at_grace(job: &mut Job, notes: &mut Notes) -> bool {
    let pid = job.found.rec.pid;
    let killed = match job.found.verdict() {
        Verdict::Gone => {
            notes.stopped(&job.pids(), false);
            Vec::new()
        }
        Verdict::Unproven(pids) => {
            notes.unproven(&job.found, pids);
            return false;
        }
        Verdict::Leader => match doze_os::process::kill_recorded(pid) {
            Ok(()) => {
                job.members = None;
                vec![pid]
            }
            Err(err) => {
                notes.failed.push(could_not_kill(pid, job, &err));
                return false;
            }
        },
        Verdict::Members(pids) => {
            let killed = signal_members(&pids, job, Some(()), notes);
            job.members = Some(killed.clone());
            killed
        }
    };
    job.stage = match killed.is_empty() {
        true => Stage::Emptying {
            since: Instant::now(),
        },
        false => Stage::Killed {
            at: Instant::now(),
            pids: killed,
        },
    };
    true
}

/// What was signalled has gone. The record goes as soon as nothing runs under it. When something still does after
/// a moment, the record is judged again whole: members that carry the token (the leader went when asked and they
/// did not) are taken up in its place, for what is left of the grace; anything else is named and the record stays.
fn emptying(job: &mut Job, since: Instant, notes: &mut Notes) -> bool {
    let pid = job.found.rec.pid;
    if identity::presence(pid) == Presence::Gone && nothing_runs_in(pid) {
        forget_record(&job.found);
        return false;
    }
    if since.elapsed() < SHOWS {
        return true;
    }
    match job.found.verdict() {
        Verdict::Gone => forget_record(&job.found),
        Verdict::Members(pids) if !job.taken_up => {
            // They were asked with their leader, or just now: the grace runs from the first ask.
            let asked = signal_members(&pids, job, None, notes);
            job.taken_up = true;
            if asked.is_empty() {
                // None could be asked (each gone since, or refused and noted): nothing to wait for.
                return false;
            }
            job.members = Some(asked);
            job.stage = Stage::Asked;
            return true;
        }
        Verdict::Leader | Verdict::Members(_) => notes.unproven(&job.found, job.pids()),
        Verdict::Unproven(pids) => notes.unproven(&job.found, pids),
    }
    false
}
