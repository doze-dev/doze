//! The resets an earlier daemon was stopped in the middle of, finished before anything can start: the person asked for
//! an empty instance, and data half removed is not data to start on. Each left its note (`admin::resetting_note`).
//!
//! The rest of the stack does not wait for one that takes long (a containers engine that never answers, a very large
//! folder): after a bound the stack starts without it. The deleting goes on, with its instance off and its name held, so
//! that nothing can turn it on or reset it again under the work ([`hold`]).

use crate::Daemon;
use crate::admin::{not_reset, owed_of, resetting_note, wipe, write_note};
use crate::container::ContainerPlanner;
use crate::container::reset::{NotReset, Owed};
use doze_control::ResetView;
use doze_engine::Engine;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// How often what is still under way is said, and how long the rest of the stack waits for it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace {
    pub(crate) say_every: Duration,
    pub(crate) within: Duration,
}

/// At a daemon's start. Whoever started it gives up on one that writes nothing for a while, so each wait is said.
pub(crate) const START: Pace = Pace {
    say_every: doze_engine::leftovers::SAY_EVERY,
    within: Duration::from_secs(30),
};

/// A reset being finished on a thread of its own.
pub(crate) struct Unfinished {
    name: String,
    job: tokio::task::JoinHandle<Finished>,
}

/// How it ended: what is said of one that is finished.
type Finished = Result<String, NotReset>;

/// Finishes each reset that is owed, all at once, and says so: when it begins, every few seconds, and how it ended. One
/// that cannot be finished leaves its instance turned off, and the line names the way on; so does one still under way at
/// the bound, which is answered. Call before anything can start.
pub(crate) async fn finish(
    e: &Engine,
    containers: &[Arc<ContainerPlanner>],
    pace: Pace,
    say: &mut (dyn FnMut(String) + Send),
) -> Vec<Unfinished> {
    let mut jobs = Vec::new();
    for inst in e.snapshot() {
        let block = containers.iter().find(|p| p.want().block == inst.name);
        if let Some(job) = begin(e, &inst.name, block.cloned()) {
            say(format!(
                "finishing the reset of {:?} that an earlier doze daemon was stopped in the middle of",
                inst.name
            ));
            jobs.push(Unfinished {
                name: inst.name,
                job,
            });
        }
    }
    let from = Instant::now();
    let (end, mut next) = (from + pace.within, from + pace.say_every);
    let mut left = Vec::new();
    for mut u in jobs {
        loop {
            tokio::select! {
                biased;
                done = &mut u.job => {
                    ended(e, &u.name, done, say).await;
                    break;
                }
                () = tokio::time::sleep_until(end) => {
                    let _ = e.set_off(&u.name, true).await;
                    say(format!(
                        "the reset of {:?} is not finished after {}s: the rest of the stack starts without it, and it stays turned off until the reset ends",
                        u.name,
                        pace.within.as_secs()
                    ));
                    left.push(u);
                    break;
                }
                () = tokio::time::sleep_until(next) => {
                    say(format!(
                        "still finishing the reset of {:?} ({}s)",
                        u.name,
                        from.elapsed().as_secs()
                    ));
                    next += pace.say_every;
                }
            }
        }
    }
    left
}

/// Starts to finish the reset of `name` when one is owed.
fn begin(
    e: &Engine,
    name: &str,
    block: Option<Arc<ContainerPlanner>>,
) -> Option<tokio::task::JoinHandle<Finished>> {
    let data = e.stack().cluster_dir(name);
    let note = resetting_note(&data);
    let owed = owed_of(&note)?;
    if block.is_none() && owed.folder_done {
        // Said when it was found; the note only waits for the container to come back.
        return None;
    }
    let agreed = block.as_ref().map(|p| owed.agreed(p.want(), &data));
    let (e, name) = (e.clone(), name.to_owned());
    Some(tokio::task::spawn_blocking(move || {
        // Off is of one run of the daemon: in this one nobody turned it off, and a reset that takes this one up must
        // not leave it so.
        if owed.off {
            let on = Owed { off: false, ..owed };
            write_note(&note, &on).map_err(NotReset::midway)?;
        }
        let did = wipe(&e, &name, block.as_deref(), agreed.as_deref(), false)?;
        Ok(match did {
            None => "its data is removed".to_owned(),
            Some(did) if block.is_some() => did.words().finished(),
            Some(did) => no_container(&did),
        })
    }))
}

/// Of an instance that was a container when its reset began: its volumes are not said to be gone.
fn no_container(did: &ResetView) -> String {
    let did = did.words();
    let folder = match did.deletes_said(None) {
        none if none.is_empty() => none,
        some => format!("deleted {some}; "),
    };
    format!(
        "it is no container any more; {folder}left {}; {}",
        did.leaves_said(None),
        did.next_said()
    )
}

/// Says how it ended. `true`: the reset is finished.
async fn ended(
    e: &Engine,
    name: &str,
    done: Result<Finished, tokio::task::JoinError>,
    say: &mut (dyn FnMut(String) + Send),
) -> bool {
    match done.unwrap_or_else(|err| Err(NotReset::midway(err.to_string()))) {
        Ok(did) => {
            say(format!(
                "finished the reset of {name:?} that an earlier doze daemon was stopped in the middle of: {did}"
            ));
            true
        }
        Err(not) => {
            let _ = e.set_off(name, true).await;
            say(format!(
                "the reset of {name:?} that an earlier doze daemon was stopped in the middle of could not be finished: {}",
                not_reset(name, &not.why)
            ));
            false
        }
    }
}

/// Holds the name of each reset that is still being finished until it ends: turned on, or reset again, the instance
/// would run on a folder being deleted. Then it goes back into the run. Before the daemon serves.
pub(crate) fn hold(d: &Daemon, left: Vec<Unfinished>) {
    for u in left {
        let held = d.claim(&u.name, "reset");
        let e = d.engine().clone();
        tokio::spawn(async move {
            let _held = held;
            let done = u.job.await;
            let mut say = |line: String| crate::say::say(format_args!("{line}"));
            if ended(&e, &u.name, done, &mut say).await {
                let _ = e.set_off(&u.name, false).await;
            }
        });
    }
}
