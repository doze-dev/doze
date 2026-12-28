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
//!
//! The processes go first: the apps are gone when the databases they use stop. An engine that does not run has nothing up,
//! and is not started to be asked.

use crate::container::{ContainerPlanner, engine};
use doze_config::Config;
use doze_containers_proto::control::ContainerPhase;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// How long the engine may take to say what runs: a person waits for a list.
const LOOKS_WITHIN: Duration = Duration::from_secs(3);

/// What runs for a stack without a daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// Each process with the block it is of.
    pub processes: Vec<(String, u32)>,
    pub containers: Vec<LeftContainer>,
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
    /// Of each container that did not stop, what its engine said.
    Containers(String),
}

/// What still runs for the stack whose data folder is `data_dir` and whose doze.hcl is `cfg` (`None`: it does not load, and
/// its containers are not known). For when no daemon runs it. It touches nothing.
#[must_use]
pub fn look(data_dir: &Path, cfg: Option<&Config>) -> Left {
    let up = cfg.map(up).unwrap_or_default();
    Left {
        processes: doze_engine::leftovers::would_stop(crate::ctl::RunDir::of(data_dir).path()),
        containers: up.into_iter().map(|(_, left)| left).collect(),
    }
}

/// Ends all of it; what was done, in a sentence each. It holds the daemon's lock meanwhile, blocks while they stop, and
/// tells `say` what it waits for.
///
/// # Errors
/// [`NotStopped`].
pub fn stop(
    data_dir: &Path,
    cfg: Option<&Config>,
    say: &mut dyn FnMut(String),
) -> Result<Vec<String>, NotStopped> {
    let _held = crate::hold_to_stop(data_dir).map_err(NotStopped::Held)?;
    let mut done: Vec<String> = crate::swept(data_dir, say).into_iter().collect();
    // After the processes: the one doze has beside each container puts it to sleep as it goes.
    let up = cfg.map(up).unwrap_or_default();
    if up.is_empty() {
        return Ok(done);
    }
    let names: Vec<String> = up.iter().map(|(_, c)| c.container.clone()).collect();
    let failed = stopped(up, say);
    if !failed.is_empty() {
        return Err(NotStopped::Containers(failed.join("; ")));
    }
    let what = match names.len() {
        1 => "container",
        _ => "containers",
    };
    done.push(format!(
        "stopped the {what} {} that ran on without doze",
        names.join(", ")
    ));
    Ok(done)
}

/// The containers of `cfg` that are up, with their planners.
fn up(cfg: &Config) -> Vec<(ContainerPlanner, LeftContainer)> {
    let own = cfg.instances.iter().filter(|i| i.shared().is_none());
    let mut all = own
        .filter_map(|i| ContainerPlanner::new(cfg, i, PathBuf::new()))
        .peekable();
    if !(all.peek()).is_some_and(|p| doze_containers_client::daemon_runs(p.socket())) {
        return Vec::new();
    }
    all.filter_map(|p| {
        let has = engine::find(p.socket(), p.want(), LOOKS_WITHIN).ok()?;
        let phase = has.container()?.phase;
        if matches!(phase, ContainerPhase::Created | ContainerPhase::Exited) || p.is_anothers() {
            return None;
        }
        let left = LeftContainer {
            block: p.want().block.clone(),
            container: p.want().container.clone(),
            asleep: phase == ContainerPhase::Asleep,
        };
        Some((p, left))
    })
    .collect()
}

/// Stops them side by side, each in its own stop time, which its engine keeps; why each that did not stop did not.
fn stopped(up: Vec<(ContainerPlanner, LeftContainer)>, say: &mut dyn FnMut(String)) -> Vec<String> {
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
    let mut failed = Vec::new();
    while !waits.is_empty() {
        match rx.recv_timeout(doze_engine::leftovers::SAY_EVERY) {
            Ok((name, done)) => {
                waits.retain(|w| *w != name);
                failed.extend(done.err());
            }
            Err(RecvTimeoutError::Timeout) => say(format!(
                "waiting for {} to stop ({}s so far)",
                waits.join(", "),
                since.elapsed().as_secs()
            )),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    failed
}

#[cfg(all(test, unix))]
#[path = "left_running_tests.rs"]
mod tests;
