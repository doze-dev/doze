//! What still runs for a stack whose daemon is gone. A daemon that ends in order leaves nothing; one that was killed leaves
//! its processes, by their records (`doze_engine::leftovers`), and its containers, which are the containers engine's and
//! run on whatever becomes of doze. `doze status` shows them and `doze down` ends them.
//!
//! | What                                   | How it ends                                                                  |
//! |----------------------------------------|------------------------------------------------------------------------------|
//! | a process proven to be the stack's     | asked as its plan says, given its grace, killed only past it (the sweep)     |
//! | a container of doze.hcl that is up     | stopped by its engine, in the container's own stop time: as a daemon's end does |
//! | one that is stopped, or was never made | left                                                                         |
//! | a shared one                           | left: its own daemon has it, and other projects use it                       |
//! | another project's, or not doze's       | left                                                                         |
//! | one that may be another project's      | left, and said                                                               |
//!
//! They end in the order a daemon ends them in: what needs another before that (`doze_engine::graph::Holds`), its process
//! and then its container. An engine that does not run has nothing up, and is not started to be asked; one that runs and
//! does not answer is said, for then nobody knows, and all the processes are stopped at once.

use crate::container::{ContainerPlanner, Made, engine};
use crate::ctl::RunDir;
use crate::{LockHolder, stopping};
use doze_config::Config;
use doze_containers_proto::control::ContainerPhase;
use doze_engine::graph::Holds;
use doze_engine::leftovers::{self, Sweep};
use doze_order::Order as _;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// How long the engine may take to say what runs, of all the containers together: a person waits for a list.
const LOOKS_WITHIN: Duration = Duration::from_secs(3);

/// What runs for a stack without a daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// Each process with the block it is of.
    pub processes: Vec<(String, u32)>,
    pub containers: Vec<LeftContainer>,
    /// Processes that may be left of a block, which cannot be proven: `doze down` does not stop them.
    pub unproven: Vec<(String, u32)>,
    /// Blocks whose container is up and may be another project's, with why: it is not stopped either.
    pub unsure: Vec<(String, String)>,
    /// Why it is not known what of the containers is up.
    pub unknown: Option<String>,
    /// Somebody stops the stack now, and still waits for these.
    pub stopping: Option<Vec<String>>,
}

/// A container that is up without a daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftContainer {
    pub block: String,
    pub container: String,
    /// It sleeps in its engine, which wakes it on a connection to the port it has there.
    pub asleep: bool,
}

/// Why something still runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStopped {
    /// A daemon has the stack's lock, or it could not be taken: nothing was stopped.
    Held(String),
    /// Of each container that did not stop, or may be up, what its engine said; and what was stopped all the same.
    Containers { why: String, done: Done },
}

/// What [`stop`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    /// It stopped something.
    pub ended: bool,
    /// A sentence of each.
    pub said: Vec<String>,
}

/// What still runs for the stack whose data folder is `data_dir` and whose doze.hcl is `cfg` (`None`: it does not load, and
/// its containers are not known). For when no daemon answers for it. It touches nothing.
#[must_use]
pub fn look(data_dir: &Path, cfg: Option<&Config>) -> Left {
    let stops_it = match crate::lock_holder(data_dir) {
        LockHolder::Nobody => false,
        // What runs is the daemon's.
        LockHolder::Named { pid, .. } => {
            let asked = stopping::is_asked(data_dir, pid);
            let waits = || stopping::waits_for(data_dir, pid).unwrap_or_default();
            return Left {
                stopping: asked.then(waits),
                ..Left::default()
            };
        }
        LockHolder::Unnamed => return Left::default(),
        LockHolder::Unknown if crate::held_by_down(data_dir) => true,
        LockHolder::Unknown => return Left::default(),
    };
    let (run, up) = (RunDir::of(data_dir), cfg.map(up).unwrap_or_default());
    let processes = leftovers::would_stop(run.path());
    let mut unproven = leftovers::still_there(run.path());
    unproven.retain(|left| !processes.contains(left));
    let containers: Vec<LeftContainer> = up.known.into_iter().map(|(_, left)| left).collect();
    let waits = || {
        let blocks = processes.iter().map(|(block, _)| block);
        let all = blocks.chain(containers.iter().map(|c| &c.block));
        let all: BTreeSet<String> = all.cloned().collect();
        all.into_iter().collect()
    };
    Left {
        stopping: stops_it.then(waits),
        processes,
        containers,
        unproven,
        unsure: up.unsure,
        unknown: up.unknown,
    }
}

/// How what is left is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// What needs another before that, and each with its whole time.
    InOrder,
    /// As a daemon stops at `doze down --now`: all at once, a process killed when it still runs two seconds later. A
    /// container keeps its own stop time, which its engine sees to; that is not waited for.
    Now,
}

/// How long a process has after `doze down --now`, as in a daemon's own stop.
const CUT_AFTER: Duration = Duration::from_secs(2);
/// How long the engine has then to take in what it is asked, and to say what is up.
const ASKED_WITHIN: Duration = Duration::from_secs(3);

/// Ends all of it. It holds the daemon's lock meanwhile, blocks while they stop, and
/// tells `say` what it waits for.
///
/// # Errors
/// [`NotStopped`].
pub fn stop(
    data_dir: &Path,
    cfg: Option<&Config>,
    pace: Pace,
    say: &mut dyn FnMut(String),
) -> Result<Done, NotStopped> {
    let _held = crate::hold_to_stop(data_dir).map_err(NotStopped::Held)?;
    let mut up = cfg.map(up).unwrap_or_default();
    let mut holds = cfg.map(|c| up.holds(c)).unwrap_or_default();
    let mut sweep = Sweep::begin(RunDir::of(data_dir).path());
    let patience = match pace {
        Pace::InOrder => None,
        Pace::Now => {
            holds = Holds::default();
            sweep.at_most(CUT_AFTER);
            Some(ASKED_WITHIN)
        }
    };
    let (mut names, mut failed, mut goes_on) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        let mut left = sweep.left();
        left.extend(up.known.iter().map(|(_, c)| c.block.clone()));
        if left.is_empty() {
            break;
        }
        let next = holds.next(&left);
        // Before its container: the process doze has beside one puts it to sleep as it goes.
        sweep.stop(&next, say);
        let (now, later) = std::mem::take(&mut up.known)
            .into_iter()
            .partition(|(_, c)| next.contains(&c.block));
        up.known = later;
        let stops = stopped(now, patience, say);
        names.extend(stops.ended);
        failed.extend(stops.failed);
        goes_on.extend(stops.asked);
    }
    let swept = sweep.end(say);
    let mut done = Done {
        ended: !swept.is_empty() || !names.is_empty() || !goes_on.is_empty(),
        said: Vec::new(),
    };
    if !swept.is_empty() {
        done.said.push(crate::entry::leftovers_said(&swept));
    }
    if !names.is_empty() {
        let what = match names.len() {
            1 => "container",
            _ => "containers",
        };
        let names = names.join(", ");
        done.said.push(format!(
            "stopped the {what} {names} that ran on without doze"
        ));
    }
    if !goes_on.is_empty() {
        done.said.push(format!(
            "the containers engine still stops {}, which has its own stop time: doze containers ps shows when it is down",
            goes_on.join(", ")
        ));
    }
    let not = up.unsure.into_iter();
    done.said
        .extend(not.map(|(_, why)| format!("not stopped: {why}")));
    failed.extend(up.unknown);
    match failed.is_empty() {
        true => Ok(done),
        false => Err(NotStopped::Containers {
            why: failed.join("; "),
            done,
        }),
    }
}

/// Whether containers may be up that nobody can name, for doze.hcl does not load: an engine runs for the doze home that
/// the stack's data folder is in.
#[must_use]
pub fn may_have_containers(home: &Path) -> bool {
    doze_containers_client::daemon_runs(&crate::container::engine_socket(home))
}

/// In what order a starting daemon stops what one that was killed left, as [`stop`] does; and why the containers engine does
/// not say what is up. With nothing left the engine is not asked.
pub(crate) fn order(run_dir: &Path, cfg: &Config) -> (Holds, Option<String>) {
    if leftovers::would_stop(run_dir).is_empty() {
        return (Holds::default(), None);
    }
    let up = up(cfg);
    (up.holds(cfg), up.unknown)
}

/// What the engine says of the containers of a stack.
#[derive(Default)]
struct Up {
    known: Vec<(ContainerPlanner, LeftContainer)>,
    unsure: Vec<(String, String)>,
    unknown: Option<String>,
}

impl Up {
    /// What goes before what. Doze's process beside each container waits on an engine that hangs until its time is over:
    /// then all at once, not one after the other.
    fn holds(&self, cfg: &Config) -> Holds {
        match self.unknown {
            None => doze_config::stack::holds(cfg),
            Some(_) => Holds::default(),
        }
    }
}

/// The containers of `cfg` that are up. The first that the engine does not say in time ends the asking.
fn up(cfg: &Config) -> Up {
    let mut up = Up::default();
    let own = cfg.instances.iter().filter(|i| i.shared().is_none());
    let all: Vec<ContainerPlanner> = own
        .filter_map(|i| ContainerPlanner::new(cfg, i, PathBuf::new()))
        .collect();
    let Some(socket) = all.first().map(|p| p.socket().to_owned()) else {
        return up;
    };
    if !doze_containers_client::daemon_runs(&socket) {
        return up;
    }
    if let Err(why) = ask(&socket, all, &mut up) {
        up.unknown = Some(format!(
            "the containers engine does not say which containers are up ({why})"
        ));
    }
    up
}

fn ask(socket: &Path, all: Vec<ContainerPlanner>, up: &mut Up) -> Result<(), String> {
    let until = Instant::now() + LOOKS_WITHIN;
    let mut c = engine::connect_within(socket, LOOKS_WITHIN)?;
    c.give_up_at(until);
    for p in all {
        let Some(v) = engine::inspect(&mut c, &p.want().container)? else {
            continue;
        };
        if matches!(v.phase, ContainerPhase::Created | ContainerPhase::Exited) {
            continue;
        }
        let (block, container) = (p.want().block.clone(), p.want().container.clone());
        match p.maker(&v) {
            Made::Here => {
                let left = LeftContainer {
                    block,
                    container,
                    asleep: v.phase == ContainerPhase::Asleep,
                };
                up.known.push((p, left));
            }
            Made::Elsewhere => {}
            Made::Unsure(why) => {
                let why = format!(
                    "the container {container} is up and may be another project's: {why}. If it is this one's: doze containers stop {container}"
                );
                up.unsure.push((block, why));
            }
        }
    }
    Ok(())
}

/// How the stop of some containers went, by their names.
#[derive(Default)]
struct Stops {
    ended: Vec<String>,
    /// Why each that did not stop did not.
    failed: Vec<String>,
    /// Those not waited for any longer.
    asked: Vec<String>,
}

/// Stops them side by side, each in its own stop time, which its engine keeps, and waits for them, no longer than
/// `patience` when there is one.
fn stopped(
    up: Vec<(ContainerPlanner, LeftContainer)>,
    patience: Option<Duration>,
    say: &mut dyn FnMut(String),
) -> Stops {
    let (tx, rx) = channel();
    let mut waits: Vec<String> = Vec::new();
    for (p, left) in up {
        waits.push(left.container.clone());
        let tx = tx.clone();
        std::thread::spawn(move || {
            let done = engine::stop_if_up(p.socket(), &left.container);
            let _ = tx.send((left.container, done));
        });
    }
    drop(tx);
    let since = Instant::now();
    let mut stops = Stops::default();
    while !waits.is_empty() {
        let left = patience.map(|p| p.saturating_sub(since.elapsed()));
        if left.is_some_and(|left| left.is_zero()) {
            break;
        }
        let step = doze_engine::leftovers::SAY_EVERY;
        match rx.recv_timeout(left.map_or(step, |left| left.min(step))) {
            Ok((name, done)) => {
                waits.retain(|w| *w != name);
                match done {
                    Ok(()) => stops.ended.push(name),
                    Err(why) => stops.failed.push(why),
                }
            }
            Err(RecvTimeoutError::Timeout) if patience.is_some() => {}
            Err(RecvTimeoutError::Timeout) => say(format!(
                "waiting for {} to stop ({}s so far)",
                waits.join(", "),
                since.elapsed().as_secs()
            )),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    stops.ended.order();
    stops.asked = waits;
    stops
}

#[cfg(all(test, unix))]
#[path = "left_running_tests.rs"]
mod tests;
