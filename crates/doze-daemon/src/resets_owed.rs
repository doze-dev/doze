//! The resets an earlier daemon was stopped in the middle of, finished before anything can start: the person asked for
//! an empty instance, and data half removed is not data to start on. Each is written down (`crate::reset_note`).
//!
//! The rest of the stack does not wait for one that takes long (a containers engine that never answers, a very large
//! folder): after a bound the stack starts without it. The deleting goes on, with its instance off and its name held, so
//! that nothing can turn it on or reset it again under the work ([`hold`]).

use crate::Daemon;
use crate::admin::not_reset;
use crate::container::reset::NotReset;
use crate::container::{ContainerPlanner, Want};
use crate::reset_note::{Place, Record, Whose};
use crate::wipe::{UnderOldName, Wipe};
use doze_control::ResetView;
use doze_engine::Engine;
use doze_order::Order;
use std::path::PathBuf;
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
    old_name: bool,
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
    /// The record of a reset asked for while the stack had another name. The block has another container now, which may
    /// start and run meanwhile.
    old_name: Option<PathBuf>,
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
        owed.extend(owed_of(e, containers, &inst.name, say));
    }
    owed.order_by_key(|j| (j.asks_engine, j.old_name.is_some()));
    wait(e, work_through(e, owed), pace, say).await
}

/// [`finish`] for the container `block` alone, which came to a daemon that runs: a shared one. Nothing starts on it
/// before (`crate::reset_note`).
pub(crate) async fn finish_one(d: &Daemon, block: &Arc<ContainerPlanner>) {
    let e = d.engine();
    let mut say = |line: String| {
        let line = crate::share::in_its_words(&block.want().block, &line);
        crate::say::say(format_args!("{line}"));
    };
    let owed = owed_of(
        e,
        std::slice::from_ref(block),
        &block.want().block,
        &mut say,
    );
    let left = wait(e, work_through(e, owed), START, &mut say).await;
    hold(d, left);
}

/// What is owed of the instance `name` and may be finished here; each is said.
fn owed_of(
    e: &Engine,
    containers: &[Arc<ContainerPlanner>],
    name: &str,
    say: &mut (dyn FnMut(String) + Send),
) -> Vec<Job> {
    let mut owed = Vec::new();
    let block = containers.iter().find(|p| p.want().block == name);
    match look(e, name, block) {
        Look::Nothing => {}
        Look::Waits(why, new) => {
            say(format!("{:?} does not start: {why}", name));
            if new && let Err(err) = e.data_is_new(name) {
                say(format!(
                    "the tasks that ran against the data of {:?} could not be told to run again: {err}",
                    name
                ));
            }
        }
        Look::Ours(job) => {
            say(format!(
                "finishing the reset of {:?} that an earlier doze daemon was stopped in the middle of",
                name
            ));
            owed.push(job);
        }
    }
    for job in block.map(|p| under_old_names(e, p)).into_iter().flatten() {
        say(format!(
            "finishing the reset of {:?} that was asked for while the stack had another name",
            name
        ));
        owed.push(job);
    }
    owed
}

/// Waits for `jobs`, and answers those that outlast `pace.within`.
async fn wait(
    e: &Engine,
    jobs: Vec<Unfinished>,
    pace: Pace,
    say: &mut (dyn FnMut(String) + Send),
) -> Vec<Unfinished> {
    let from = Instant::now();
    let (end, mut next) = (from + pace.within, from + pace.say_every);
    let mut left = Vec::new();
    for mut u in jobs {
        loop {
            tokio::select! {
                biased;
                done = &mut u.ended => {
                    ended(e, &u, done, say).await;
                    break;
                }
                () = tokio::time::sleep_until(end) => {
                    say(late(e, &u, pace.within).await);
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

/// What is said of `u` at the bound: its instance is turned off for it, unless it is no work on what that has now.
async fn late(e: &Engine, u: &Unfinished, within: Duration) -> String {
    let (name, secs) = (&u.name, within.as_secs());
    if u.old_name {
        return format!(
            "the reset of {name:?} under the stack's other name is not finished after {secs}s: {name} starts meanwhile, on what it has now"
        );
    }
    let _ = e.set_off(name, true).await;
    format!(
        "the reset of {name:?} is not finished after {secs}s: the rest of the stack starts without it, and it stays turned off until the reset ends"
    )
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
        old_name: None,
        asks_engine: block.is_some() && owing.record.is_some(),
    })
}

fn under_old_names(e: &Engine, block: &Arc<ContainerPlanner>) -> Vec<Job> {
    let want = block.want();
    let all = Place::of(&e.stack()).of_old_names(&want.block, Some(&want.container));
    let job = |r: Record| Job {
        name: want.block.clone(),
        block: Some(block.clone()),
        agreed: Vec::new(),
        old_name: Some(r.path),
        asks_engine: true,
    };
    all.into_iter().map(job).collect()
}

/// Does `jobs` in their order, on a thread of their own.
fn work_through(e: &Engine, jobs: Vec<Job>) -> Vec<Unfinished> {
    let mut all = Vec::new();
    let mut todo = Vec::new();
    for job in jobs {
        let (tell, ended) = oneshot::channel();
        all.push(Unfinished {
            name: job.name.clone(),
            old_name: job.old_name.is_some(),
            ended,
        });
        todo.push((job, tell));
    }
    if !todo.is_empty() {
        let e = e.clone();
        doze_os::task::apart("reset", move || {
            for (job, tell) in todo {
                let _ = tell.send(done(&e, &job));
            }
        });
    }
    all
}

fn done(e: &Engine, job: &Job) -> Finished {
    if let (Some(path), Some(p)) = (&job.old_name, &job.block) {
        let its = UnderOldName {
            engine: e,
            name: &job.name,
            container: p,
            path,
        };
        return Ok(under_old_name(its.run()?, p.want()));
    }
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

/// Of a reset under another stack name: what went, and that the block's own data did not.
fn under_old_name(did: Option<ResetView>, now: &Want) -> String {
    let did = did.unwrap_or_default().words();
    let deleted = match did.deletes_said(None) {
        none if none.is_empty() => "nothing of it was there any more".to_owned(),
        some => format!("deleted {some}"),
    };
    let left = match did.leaves_said(None) {
        none if none.is_empty() => none,
        some => format!("; left {some}"),
    };
    let again = match did.again.as_slice() {
        [] => String::new(),
        [one] => format!("; {one} runs again when it is next needed"),
        all => format!("; {} run again when they are next needed", all.join(", ")),
    };
    format!("{deleted}{left}; what it has as {} stays{again}", now.stack)
}

/// Says how it ended. `true`: the reset is finished.
async fn ended(
    e: &Engine,
    u: &Unfinished,
    done: Result<Finished, oneshot::error::RecvError>,
    say: &mut (dyn FnMut(String) + Send),
) -> bool {
    let name = &u.name;
    match done.unwrap_or_else(|err| {
        Err(NotReset::midway(format!(
            "it ended before it was done ({err})"
        )))
    }) {
        Ok(did) if u.old_name => {
            say(format!(
                "finished the reset of {name:?} that was asked for while the stack had another name: {did}"
            ));
            true
        }
        Err(not) if u.old_name => {
            say(format!(
                "the reset of {name:?} that was asked for while the stack had another name could not be finished: {}. What {name} has now is not touched, and it starts; doze tries again at its next start",
                not.why
            ));
            false
        }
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
    for mut u in left {
        // One under another stack name is no work on what the instance has now.
        let held = (!u.old_name).then(|| d.claim(&u.name, "reset"));
        let (e, shares) = (d.engine().clone(), d.inner.shares.clone());
        doze_os::task::spawn(async move {
            let _held = held;
            let done = (&mut u.ended).await;
            let mut say = |line: String| crate::say::say(format_args!("{line}"));
            // A shared one that a person turned off is off in the next daemon too.
            let off = |s: &crate::share::Shares| s.is_off(&u.name);
            let whole = ended(&e, &u, done, &mut say).await;
            if whole && !u.old_name && !shares.as_ref().is_some_and(off) {
                let _ = e.set_off(&u.name, false).await;
            }
        });
    }
}
