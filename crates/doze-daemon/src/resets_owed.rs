//! The resets an earlier daemon was stopped in the middle of, finished before anything can start: the person asked for
//! an empty instance, and data half removed is not data to start on. Each is written down (`crate::reset_note`).
//!
//! The rest of the stack does not wait for one that takes long (a containers engine that never answers, a very large
//! folder): after a bound the stack starts without it. The deleting goes on, with its instance off and its name held, so
//! that nothing can turn it on or reset it again under the work ([`hold`]).

use crate::Daemon;
use crate::admin::not_reset;
use crate::container::ContainerPlanner;
use crate::container::reset::NotReset;
use crate::reset_note::{Place, Record, Whose};
use crate::wipe::Wipe;
use doze_control::ResetView;
use doze_engine::Engine;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;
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

/// A reset being finished behind the daemon.
pub(crate) struct Unfinished {
    name: String,
    /// Hears how it ended; nothing when the work ended without a word.
    ended: oneshot::Receiver<Finished>,
}

/// How it ended: what is said of one that is finished.
type Finished = Result<String, NotReset>;

/// One that is owed, and may be finished by the daemon itself.
struct Job {
    name: String,
    block: Option<Arc<ContainerPlanner>>,
    agreed: Vec<String>,
    /// The containers engine has to be asked.
    asks_engine: bool,
}

/// Finishes each reset that is owed, and says so: when it begins, every few seconds, and how it ended. One that cannot be
/// finished leaves its instance turned off, and the line names the way on; so does one still under way at the bound,
/// which is answered. One that is not this project's to finish, or that a person has to be asked about, is said, and its
/// instance does not start (`crate::reset_note`). Call before anything can start.
///
/// They are done one after another, on one thread: the daemon has few that may block, and each may wait long for an
/// engine that says nothing. Those that need no engine come first.
pub(crate) async fn finish(
    e: &Engine,
    containers: &[Arc<ContainerPlanner>],
    pace: Pace,
    say: &mut (dyn FnMut(String) + Send),
) -> Vec<Unfinished> {
    let mut owed = Vec::new();
    for inst in e.snapshot() {
        let block = containers.iter().find(|p| p.want().block == inst.name);
        match look(e, &inst.name, block) {
            Look::Nothing => {}
            Look::Waits(why, new) => {
                say(format!("{:?} does not start: {why}", inst.name));
                if new && let Err(err) = e.data_is_new(&inst.name) {
                    say(format!(
                        "the tasks that ran against the data of {:?} could not be told to run again: {err}",
                        inst.name
                    ));
                }
            }
            Look::Ours(job) => {
                say(format!(
                    "finishing the reset of {:?} that an earlier doze daemon was stopped in the middle of",
                    inst.name
                ));
                owed.push(job);
            }
        }
    }
    owed.sort_by_key(|j| j.asks_engine);
    let jobs = work_through(e, owed);
    let from = Instant::now();
    let (end, mut next) = (from + pace.within, from + pace.say_every);
    let mut left = Vec::new();
    for mut u in jobs {
        loop {
            tokio::select! {
                biased;
                done = &mut u.ended => {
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

/// What is owed of one instance.
enum Look {
    Nothing,
    /// Why it does not start until somebody else, or a person, has the rest deleted; `true`: it will start empty.
    Waits(String, bool),
    Ours(Job),
}

fn look(e: &Engine, name: &str, block: Option<&Arc<ContainerPlanner>>) -> Look {
    let place = Place::of(&e.stack());
    let its = block.map(|p| p.want().container.as_str());
    let owing = place.owing(name, its);
    let Some(why) = place.barred(name, its) else {
        // Said when it was found; the record only waits for the block to be a container again.
        return Look::Nothing;
    };
    if !owing.may_finish() {
        // Another project's reset empties the container this one has too. In any other case the reset a person asks for
        // tells the tasks.
        let theirs = |r: &Record| matches!(r.whose, Whose::Another(_)) && r.owed.empty;
        return Look::Waits(why, owing.record.as_ref().is_some_and(theirs));
    }
    Look::Ours(Job {
        name: name.to_owned(),
        block: block.cloned(),
        agreed: place.agreed(&owing, name),
        asks_engine: block.is_some() && owing.record.is_some(),
    })
}

/// Does `jobs` in their order, on a thread of their own.
fn work_through(e: &Engine, jobs: Vec<Job>) -> Vec<Unfinished> {
    let mut all = Vec::new();
    let mut todo = Vec::new();
    for job in jobs {
        let (tell, ended) = oneshot::channel();
        let name = job.name.clone();
        all.push(Unfinished { name, ended });
        todo.push((job, tell));
    }
    if !todo.is_empty() {
        let e = e.clone();
        tokio::task::spawn_blocking(move || {
            for (job, tell) in todo {
                let _ = tell.send(done(&e, &job));
            }
        });
    }
    all
}

fn done(e: &Engine, job: &Job) -> Finished {
    let wipe = Wipe {
        engine: e,
        name: &job.name,
        container: job.block.as_deref(),
        agreed: &job.agreed,
        asked_now: false,
    };
    Ok(match wipe.run()? {
        None => "its data folder is removed".to_owned(),
        Some(did) if job.block.is_some() => did.words().finished(),
        Some(did) => no_container(&did),
    })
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
    done: Result<Finished, oneshot::error::RecvError>,
    say: &mut (dyn FnMut(String) + Send),
) -> bool {
    match done.unwrap_or_else(|err| {
        Err(NotReset::midway(format!(
            "it ended before it was done ({err})"
        )))
    }) {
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
            let done = u.ended.await;
            let mut say = |line: String| crate::say::say(format_args!("{line}"));
            if ended(&e, &u.name, done, &mut say).await {
                let _ = e.set_off(&u.name, false).await;
            }
        });
    }
}
