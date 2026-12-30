//! What still runs for a stack whose daemon is gone. A daemon that ends in order leaves nothing; one that was killed leaves
//! its processes, by their records (`doze_engine::leftovers`), and its containers, which are the containers engine's and
//! run on whatever becomes of doze. `doze status` shows them and `doze down` ends them.
//!
//! | What                                   | How it ends                                                                  |
//! |----------------------------------------|------------------------------------------------------------------------------|
//! | a process proven to be the stack's     | asked as its plan says, given its grace, killed only past it (the sweep)     |
//! | a container of doze.hcl that is up     | stopped by its engine, in the container's own stop time, or 2 s with `--now`: as a daemon's end does |
//! | one that is stopped, or was never made | left                                                                         |
//! | a shared one                           | left: its own daemon has it, and other projects use it                       |
//! | another project's, or not doze's       | left                                                                         |
//! | one that may be another project's      | left, and said                                                               |
//!
//! A container that a daemon said it could not stop (`not_stopped.rs`) is one of the stack's, in doze.hcl or not.
//!
//! They end in the order a daemon ends them in: what needs another before that (`doze_engine::graph::Holds`), its process
//! and then its container. An engine that does not run has nothing up, and is not started to be asked; one that runs and
//! does not answer is said, for then nobody knows, and all the processes are stopped at once.

use crate::container::{ContainerPlanner, Made, engine};
use crate::ctl::RunDir;
use crate::not_stopped::{self, MayRun};
use crate::{LockHolder, after_stop, stopping};
use doze_config::Config;
use doze_containers_proto::control::{ContainerPhase, ContainerView};
use doze_engine::graph::Holds;
use doze_engine::leftovers::{self, Sweep};
use doze_order::Order as _;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// How long the engine may take to say what runs, of all the containers together: a person waits for a list.
const LOOKS_WITHIN: Duration = doze_containers_client::patience::HELLO_WITHIN;
/// And before a stop, which a pause of the engine is not to decide.
const STOPS_WITHIN: Duration = Duration::from_secs(10);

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
    /// Of each container that did not stop, or may be up, what its engine said; what was stopped all the same; and what is
    /// known of each block now.
    Containers {
        why: String,
        done: Done,
        blocks: Vec<after_stop::Block>,
    },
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
            // One that has not said yet what it waits for has all that runs.
            let runs = || {
                let runs = leftovers::running(RunDir::of(data_dir).path());
                let blocks: BTreeSet<String> = runs.into_iter().map(|(block, _)| block).collect();
                blocks.into_iter().collect()
            };
            let waits = || stopping::waits_for(data_dir, pid).unwrap_or_else(runs);
            return Left {
                stopping: asked.then(waits),
                ..Left::default()
            };
        }
        LockHolder::Unnamed => return Left::default(),
        LockHolder::Unknown if crate::held_by_down(data_dir) => true,
        LockHolder::Unknown => return Left::default(),
    };
    let run = RunDir::of(data_dir);
    let up = up(run.path(), cfg, Asks::Look);
    let processes = leftovers::would_stop(run.path());
    let mut unproven = leftovers::still_there(run.path());
    unproven.retain(|left| !processes.contains(left));
    let containers = up.known;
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
        unknown: up.unknown.map(|why| not_said(&why)),
    }
}

/// How what is left is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// What needs another before that, and each with its whole time.
    InOrder,
    /// As a daemon stops at `doze down --now`: all at once, and killed when it still runs two seconds later, a container by
    /// its engine. One that is being put to sleep already keeps its own stop time; a long one is not waited for
    /// (`ENDS_WITHIN`).
    Now,
}

/// How long each has after `doze down --now`, as in a daemon's own stop.
const CUT_AFTER: Duration = Duration::from_secs(2);
/// How long the engine has then to take in what it is asked. One that does not greet after that is not waited for.
const ASKED_WITHIN: Duration = Duration::from_secs(3);
/// And one that does. A container is killed long before that; one that was being put to sleep already is not cut short, so
/// this is a little more than the ten seconds it has when nothing gives it its own stop time. Those with a longer one go on
/// stopping without anybody who waits.
const ENDS_WITHIN: Duration = Duration::from_secs(13);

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
    let run = RunDir::of(data_dir);
    // One that hung for the daemon just now is not waited for as long again.
    let looks = match pace == Pace::Now || !not_stopped::names(run.path()).is_empty() {
        true => LOOKS_WITHIN,
        false => STOPS_WITHIN,
    };
    let mut up = up(run.path(), cfg, Asks::Stop(looks));
    let had = up
        .known
        .iter()
        .map(|c| (c.container.clone(), c.block.clone()));
    let had: Vec<(String, String)> = had.collect();
    for p in cfg.into_iter().flat_map(own) {
        let its = |c: &LeftContainer| c.container == p.want().container && !c.asleep;
        // Nobody waits for a first start here: a person wants it down.
        if up.known.iter().any(its) {
            p.left_alone(Duration::ZERO, &|| false, &mut |_| ());
            if p.is_unfinished() {
                say(crate::container::cut_said(&p.want().block));
            }
        }
    }
    let mut holds = cfg.map(|c| up.holds(c)).unwrap_or_default();
    let mut sweep = Sweep::begin(run.path());
    let patience = match pace {
        Pace::InOrder => None,
        Pace::Now => {
            holds = Holds::default();
            sweep.at_most(CUT_AFTER);
            Some(ASKED_WITHIN)
        }
    };
    let mut stops = Stops::default();
    loop {
        let mut left = sweep.left();
        left.extend(up.known.iter().map(|c| c.block.clone()));
        if left.is_empty() {
            break;
        }
        let next = holds.next(&left);
        // Before its container: the process doze has beside one puts it to sleep as it goes.
        sweep.stop(&next, say);
        let (now, later) = std::mem::take(&mut up.known)
            .into_iter()
            .partition(|c| next.contains(&c.block));
        up.known = later;
        stops.and(stopped(&up.socket, now, patience, say));
    }
    let done = said(&sweep.end(say), &stops, &up);
    let blocks = after_stop::blocks(run.path(), cfg, (&had, &stops, &up));
    let failed = still_up(stops, up);
    if failed.is_empty() {
        let _ = not_stopped::forget(run.path());
        return Ok(done);
    }
    Err(NotStopped::Containers {
        why: in_one(&failed),
        done,
        blocks,
    })
}

/// What was stopped, for a person, and what is not this stack's to stop.
fn said(swept: &[doze_engine::pidfile::Swept], stops: &Stops, up: &Up) -> Done {
    let names = &stops.ended;
    let mut done = Done {
        ended: !swept.is_empty() || !names.is_empty(),
        said: Vec::new(),
    };
    if !swept.is_empty() {
        done.said.push(crate::entry::leftovers_said(swept));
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
    let not = up.unsure.iter();
    done.said
        .extend(not.map(|(_, why)| format!("not stopped: {why}")));
    done
}

/// Why each container that is not known to be down is not: what the engine said ends with its own way out, so it is last.
fn still_up(stops: Stops, up: Up) -> Vec<String> {
    let then = |why: String| match why.contains(FIX) {
        true => format!("{why}. Once it answers, doze down stops them"),
        false => why,
    };
    let mut failed: Vec<String> = stops.failed.into_iter().map(then).collect();
    if !stops.asked.is_empty() {
        failed.push(format!(
            "the containers engine was asked to stop {}, which still stops: a container that was stopping already keeps its own stop time{FIX}it goes on by itself; doze containers ps shows when it is down, and doze down waits for it",
            stops.asked.join(", ")
        ));
    }
    failed.extend(up.unknown.map(|why| {
        let run = if up.not_said.len() == 1 {
            "runs"
        } else {
            "run"
        };
        then(format!(
            "whether {} still {run} is not known: {why}",
            up.not_said.join(", ")
        ))
    }));
    failed
}

/// All of `failed` as one text: a way out that the engine's words end with is there once, at the end.
fn in_one(failed: &[String]) -> String {
    let parts = failed.iter().map(|why| match why.split_once(FIX) {
        Some((why, fix)) => (why, Some(fix)),
        None => (why.as_str(), None),
    });
    let (said, fixes): (Vec<&str>, Vec<Option<&str>>) = parts.unzip();
    let fix = fixes.into_iter().flatten().last();
    let fix = fix.map(|fix| format!("{FIX}{fix}")).unwrap_or_default();
    format!("{}{fix}", said.join("; "))
}

/// Before the way out, in what the engine's side says.
const FIX: &str = "\nfix: ";

fn not_said(why: &str) -> String {
    format!("the containers engine does not say which containers are up: {why}")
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
    let up = up(run_dir, Some(cfg), Asks::Look);
    (up.holds(cfg), up.unknown.map(|why| not_said(&why)))
}

/// What the engine says of the containers of a stack.
#[derive(Default)]
pub(crate) struct Up {
    /// Where the engine answers.
    socket: PathBuf,
    known: Vec<LeftContainer>,
    pub(crate) unsure: Vec<(String, String)>,
    unknown: Option<String>,
    /// The containers of which the engine did not say it, by their names.
    pub(crate) not_said: Vec<String>,
    /// Those of them that a daemon wrote down as not stopped.
    pub(crate) noted: Vec<String>,
    /// The block of each container of doze.hcl.
    blocks: BTreeMap<String, String>,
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

/// Who asks the engine what is up.
#[derive(Clone, Copy)]
enum Asks {
    /// Somebody who only looks: that starts no engine.
    Look,
    /// Somebody who stops it, and gives an engine that runs so long.
    Stop(Duration),
}

/// An engine that was killed leaves its virtual machine, and nobody can look into that.
const NO_ENGINE: &str = "the containers engine does not run, but its virtual machine does\nfix: doze down starts the engine and stops them; doze up goes on with them";

/// The containers of `cfg` that are up, and those that a daemon with the run folder `run` could not stop. The first that the
/// engine does not say in time ends the asking.
fn up(run: &Path, cfg: Option<&Config>, asks: Asks) -> Up {
    let mut up = Up::default();
    let own: Vec<ContainerPlanner> = cfg.into_iter().flat_map(own).collect();
    let (there, mut others) = not_stopped::read(run).unwrap_or_default();
    // Nothing ever started one, so whatever has its name is not this project's.
    if others.is_empty()
        && run
            .parent()
            .is_some_and(|dir| !doze_projects::ever_ran(dir))
    {
        return up;
    }
    up.noted = others.iter().map(MayRun::name).collect();
    others.retain(|c| own.iter().all(|p| p.want().container != c.name()));
    up.socket = match own.first() {
        Some(p) => p.socket().to_owned(),
        None if others.is_empty() => return up,
        None => there,
    };
    let runs = doze_containers_client::daemon_runs(&up.socket);
    if !runs && !doze_containers_client::machine_runs(&up.socket) {
        return up;
    }
    let blocks = own.iter().map(ContainerPlanner::want);
    up.blocks = blocks
        .map(|w| (w.container.clone(), w.block.clone()))
        .collect();
    let names = own.iter().map(|p| p.want().container.clone());
    up.not_said = names.chain(others.iter().map(MayRun::name)).collect();
    let within = match asks {
        Asks::Look if !runs => {
            up.unknown = Some(NO_ENGINE.to_owned());
            return up;
        }
        Asks::Look => LOOKS_WITHIN,
        Asks::Stop(within) => doze_containers_client::patience::hello_within(&up.socket, within),
    };
    let until = Instant::now() + within;
    up.unknown = ask((within, until), (own, others), &mut up).err();
    // Whichever of the waits had the last of the time.
    if up.unknown.is_some() && Instant::now() >= until {
        up.unknown = Some(engine::not_in_time(&up.socket, within));
    }
    up
}

/// The planners of the containers of `cfg` that are its own.
fn own(cfg: &Config) -> impl Iterator<Item = ContainerPlanner> + '_ {
    let own = cfg.instances.iter().filter(|i| i.shared().is_none());
    own.filter_map(|i| ContainerPlanner::new(cfg, i, PathBuf::new()))
}

fn ask(
    (within, until): (Duration, Instant),
    (own, others): (Vec<ContainerPlanner>, Vec<MayRun>),
    up: &mut Up,
) -> Result<(), String> {
    let mut c = engine::connect_within(&up.socket, within)?;
    c.give_up_at(until);
    for p in own {
        let name = &p.want().container;
        let there = engine::inspect(&mut c, name)?;
        up.not_said.retain(|n| n != name);
        if let Some(v) = there.filter(engine::is_up) {
            up.is_there(&p, &v);
        }
    }
    for its in others {
        let mut there = match &its {
            MayRun::Container { id, .. } => Vec::from_iter(engine::inspect(&mut c, id)?),
            MayRun::Of(owner) => crate::container::for_modules::owned(&mut c, owner)?,
        };
        up.not_said.retain(|n| *n != its.name());
        there.retain(|v| match &its {
            MayRun::Container { name, .. } => engine::is_up(v) && v.name == *name,
            MayRun::Of(_) => engine::is_up(v),
        });
        up.known
            .extend(there.iter().map(|v| LeftContainer::of(its.name(), v)));
    }
    Ok(())
}

impl Up {
    /// The block of the container `name`, or that name.
    pub(crate) fn block_of<'a>(&'a self, name: &'a str) -> &'a str {
        self.blocks.get(name).map_or(name, String::as_str)
    }

    /// The container `v` is up, and has the name of the one of `p`.
    fn is_there(&mut self, p: &ContainerPlanner, v: &ContainerView) {
        let (block, container) = (p.want().block.clone(), &v.name);
        match p.maker(v) {
            Made::Here => self.known.push(LeftContainer::of(block, v)),
            Made::Elsewhere => {}
            Made::Unsure(why) => {
                let why = format!(
                    "the container {container} is up and may be another project's: {why}. If it is this one's: doze containers stop {container}"
                );
                self.unsure.push((block, why));
            }
        }
    }
}

impl LeftContainer {
    fn of(block: String, v: &ContainerView) -> LeftContainer {
        LeftContainer {
            block,
            container: v.name.clone(),
            asleep: v.phase == ContainerPhase::Asleep,
        }
    }
}

/// How the stop of some containers went, by their names.
#[derive(Default)]
pub(crate) struct Stops {
    pub(crate) ended: Vec<String>,
    /// Why each that did not stop did not.
    failed: Vec<String>,
    /// Those not waited for any longer.
    asked: Vec<String>,
}

impl Stops {
    fn and(&mut self, more: Stops) {
        self.ended.extend(more.ended);
        self.failed.extend(more.failed);
        self.asked.extend(more.asked);
    }
}

/// Stops them side by side, each in its own stop time, which its engine keeps, and waits for them. With a `patience`
/// ([`Pace::Now`]) no longer than that, and each has [`CUT_AFTER`].
fn stopped(
    socket: &Path,
    up: Vec<LeftContainer>,
    patience: Option<Duration>,
    say: &mut dyn FnMut(String),
) -> Stops {
    let grace = patience.and_then(|_| u32::try_from(CUT_AFTER.as_secs()).ok());
    let (tx, rx) = channel();
    let mut waits: Vec<String> = Vec::new();
    for left in up {
        waits.push(left.container.clone());
        let (tx, socket) = (tx.clone(), socket.to_owned());
        std::thread::spawn(move || {
            let done = engine::stop_if(&socket, &left.container, grace, |_| true);
            let _ = tx.send((left.container, done));
        });
    }
    drop(tx);
    let since = Instant::now();
    let mut stops = Stops::default();
    let mut patience = patience;
    while !waits.is_empty() {
        let left = patience.map(|p| p.saturating_sub(since.elapsed()));
        if left.is_some_and(|left| left.is_zero()) {
            if patience == Some(ASKED_WITHIN) && engine::silent(socket, ASKED_WITHIN).is_none() {
                patience = Some(ENDS_WITHIN);
                continue;
            }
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
            Err(RecvTimeoutError::Timeout) if patience == Some(ASKED_WITHIN) => {}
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
