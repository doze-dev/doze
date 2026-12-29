//! What a save does to the instance that watches the file (Go's `startWatch`, which stopped first and built after).
//!
//! What it is built by (the tasks it waits for) runs first, while the old one goes on: only when all of that went well is
//! it stopped, and started anew. A build that fails costs nothing: the old one runs on, says so as a condition, and is
//! watched still, so the save that mends it does the same again.
//!
//! What has no build of its own (`go run`, an interpreter) can only fail once it is started. Then nothing runs, but the
//! files are still looked at, and the next save starts it; so does one after a first start that failed, or a crash. What
//! failed because of it comes back with it: nobody asks for those again. What a person put to sleep or stopped is not
//! watched, and a save wakes nothing of it.
//!
//! An `env_file` is looked at whether or not the block has `watch`, for a program reads its variables only when it is
//! started. A save of it counts when a variable has another value than the program got ([`crate::env_file`]).

use crate::engine::{Core, Engine, Live};
use crate::env_file::Next;
use crate::error::Error;
use crate::events::Cause;
use crate::stack::{Service, When};
use crate::state::State;
use crate::watch::{Before, React, Set, Watching};
use doze_module_proto::msg::health::{Condition, Level};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How often one save is acted on again because files moved meanwhile. A person who saves twice is followed; a build or a
/// start that writes what is watched each time is not followed for ever.
const ROUNDS: usize = 3;

/// The condition of one that runs on after a build that failed, and whose report it is.
const BEHIND: &str = "behind_the_files";
const FROM: &str = "watch";

/// What is known of the files of one instance.
#[derive(Debug, Default)]
pub(crate) struct Saves {
    /// The look at them; `None`: not watched.
    watching: Option<Watching>,
    /// A save is being acted on.
    busy: bool,
    /// The files moved while that went on, or while it was starting: which.
    again: Option<PathBuf>,
    /// What it needs that could not be woken, of its last start.
    failed_on: Option<String>,
}

impl Saves {
    /// Not watched any more: it is stopped, or was put to sleep.
    pub(crate) fn end(&mut self) {
        self.watching = None;
        self.again = None;
        self.failed_on = None;
    }

    /// Its start could not wake `need`.
    pub(crate) fn failed_on(&mut self, need: &str) {
        self.failed_on = Some(need.to_owned());
    }
}

/// The start of `name` is over, and it runs, whether or not its `on_ready` steps went well: what was saved in its `env_file` after the program was given it is acted on.
pub(crate) fn started(e: &Engine, name: &str) {
    start_is_over(e, name);
    let Ok(svc) = e.service(name) else {
        return;
    };
    if let Some(file) = crate::env_file::beside_watch(&watched(e, &svc), &svc) {
        doze_os::task::spawn(saved(e.clone(), name.to_owned(), file));
    }
}

fn start_is_over(e: &Engine, name: &str) {
    of_its_env_file(e, name, |given| given.is_over(std::time::Instant::now()));
}

fn of_its_env_file(e: &Engine, name: &str, act: impl FnOnce(&mut crate::env_file::Given)) {
    e.update(|c| {
        if let Some(l) = c.live.get_mut(name) {
            act(&mut l.env_file);
        }
    });
}

/// A person asked for `name`.
pub(crate) fn asked_for(e: &Engine, name: &str) {
    of_its_env_file(e, name, crate::env_file::Given::forgive);
}

/// A start of `svc` begins: what is saved from now on counts, should it fail.
pub(crate) fn starts(e: &Engine, svc: &Service) {
    let before = crate::env_file::before(svc);
    e.update(|c| {
        let live = c.live.entry(svc.name.clone()).or_default();
        live.env_file.starts(before);
        live.saves.end();
        live.saves.watching = look_at(e, svc, live.env_file.before());
    });
}

/// It runs: the files are looked at afresh, so that what it wrote while it started is no save. Its `env_file` is looked at from
/// where it was read: what it has of that decides there.
pub(crate) fn runs(e: &Engine, live: &mut Live, svc: &Service) {
    live.saves.end();
    live.saves.watching = look_at(e, svc, live.env_file.before());
}

/// Its start failed: what was saved meanwhile is acted on now. What it was given is compared with its `env_file` in any case,
/// for a program may write that and end before the first look at the files.
pub(crate) fn start_failed(e: &Engine, name: &str) {
    start_is_over(e, name);
    of_its_env_file(e, name, |given| given.ends(std::time::SystemTime::now()));
    let svc = e.service(name).ok();
    let file = svc.and_then(|svc| crate::env_file::beside_watch(&watched(e, &svc), &svc));
    let path = e.update(|c| {
        let live = c.live.get_mut(name)?;
        let file = file.filter(|_| live.env_file.has_read());
        let path = live.saves.again.take().or(file);
        if live.saves.busy {
            // Whoever is at it takes this up next.
            live.saves.again = path;
            return None;
        }
        path
    });
    if let Some(path) = path {
        doze_os::task::spawn(saved(e.clone(), name.to_owned(), path));
    }
}

/// What `watch` has looked at for `svc`.
fn watched(e: &Engine, svc: &Service) -> Vec<Set> {
    crate::tasks::watch_sets(&e.stack(), svc)
}

fn look_at(e: &Engine, svc: &Service, before: Option<Before>) -> Option<Watching> {
    let mut sets = watched(e, svc);
    let env_file = crate::env_file::beside_watch(&sets, svc);
    sets.extend(env_file.as_deref().and_then(crate::env_file::set));
    if sets.is_empty() {
        return None;
    }
    let (eng, name) = (e.clone(), svc.name.clone());
    // A task of its own: the hub's lock is held here, and what a save does ends this watching.
    let react: React = Box::new(move |path| {
        doze_os::task::spawn(saved(eng.clone(), name.clone(), path));
    });
    let before = before.filter(|_| env_file.is_some());
    Some(e.watch_hub().watch(sets, react, before))
}

/// `path` was saved: acted on now, or, while something is under way already, after it.
async fn saved(e: Engine, name: String, path: PathBuf) {
    let of_env = is_env_file(&e, &name, &path);
    let mine = e.update(|c| {
        let starting = c.m.starting(&name);
        let Some(saves) = c.live.get_mut(&name).map(|l| &mut l.saves) else {
            return false;
        };
        if saves.watching.is_none() {
            return false;
        }
        if saves.busy || starting {
            // What is saved under `watch` always counts, so the other does not take its place.
            if !(of_env && saves.again.is_some()) {
                saves.again = Some(path.clone());
            }
            return false;
        }
        saves.busy = true;
        saves.again = None;
        true
    });
    if !mine {
        return;
    }
    let mut next = Some(path);
    for _ in 0..ROUNDS {
        let Some(path) = next.take() else {
            break;
        };
        act(&e, &name, path).await;
        next = again(&e, &name);
    }
    e.update(|c| {
        if let Some(l) = c.live.get_mut(&name) {
            l.saves.busy = false;
        }
    });
    // How often that one is followed is decided by what its program has of it, so its last save is never left out.
    if let Some(path) = next.filter(|p| is_env_file(&e, &name, p)) {
        look_anew(&e, &name, path);
    }
}

/// Acts on `path` in a task of its own.
fn look_anew(e: &Engine, name: &str, path: PathBuf) {
    doze_os::task::spawn(saved(e.clone(), name.to_owned(), path));
}

/// Whether `path` is the `env_file` of `name`, and not looked at for `watch` too.
fn is_env_file(e: &Engine, name: &str, path: &Path) -> bool {
    e.service(name).is_ok_and(|svc| {
        crate::env_file::beside_watch(&watched(e, &svc), &svc).is_some_and(|f| f == path)
    })
}

/// What was saved since the last look at this.
fn again(e: &Engine, name: &str) -> Option<PathBuf> {
    e.update(|c| c.live.get_mut(name)?.saves.again.take())
}

/// Builds what `name` runs, then puts the new one in the place of the old one, then brings back what had failed for want
/// of it.
async fn act(e: &Engine, name: &str, mut path: PathBuf) {
    let Ok(svc) = e.service(name) else {
        return;
    };
    if is_env_file(e, name, &path) {
        match crate::env_file::next(e, &svc, &path) {
            Next::Restart => {}
            Next::Nothing => return,
            Next::Wait(quiet, turn) => return look_again(e, name, path, (quiet, turn)),
        }
    } else {
        asked_for(e, name);
    }
    let mut back = Vec::new();
    if let Some(run) = e.run_of(name) {
        for _ in 0..ROUNDS {
            tracing::info!("\"{name}\": {} changed, building", path.display());
            match build(e, &svc, &path).await {
                Ok(built) => back = built,
                Err((task, err)) => return behind(e, (name, run), &path, (&task, &err)),
            }
            match again(e, name) {
                // The program reads its `env_file` when it is started, which comes next.
                Some(p) if !is_env_file(e, name, &p) => path = p,
                _ => break,
            }
        }
        // Somebody stopped it, or started it again, while it was built.
        if e.run_of(name) != Some(run) {
            return;
        }
        tracing::info!("\"{name}\": {} changed, restarting", path.display());
        if let Err(err) = e.stop_run(name, run, cause(&path)).await {
            tracing::warn!("restarting \"{name}\": {err}");
            return;
        }
    } else if !failed(e, name) {
        return;
    }
    match e.wake(name, cause(&path)).await {
        Ok(_) => {
            back.push(name.to_owned());
            bring_back(e, back, &path).await;
        }
        Err(err) => tracing::warn!("restarting \"{name}\": {err}"),
    }
}

/// Looks at the `env_file` again after `quiet`, unless it changes meanwhile or `name` is started.
fn look_again(e: &Engine, name: &str, path: PathBuf, (quiet, turn): (Duration, u64)) {
    let (e, name) = (e.clone(), name.to_owned());
    doze_os::task::spawn(async move {
        tokio::time::sleep(quiet).await;
        let due = e.update(|c| Some(c.live.get_mut(&name)?.env_file.wait_is_over(turn)));
        if due == Some(true) {
            saved(e, name, path).await;
        }
    });
}

fn cause(path: &std::path::Path) -> Cause {
    Cause::Watch(path.to_string_lossy().into_owned())
}

/// Not running, and not because somebody wanted that.
fn failed(e: &Engine, name: &str) -> bool {
    e.get(name)
        .is_some_and(|i| matches!(i.state, State::Failed | State::Crashing) && !i.off)
}

/// Runs the tasks that `svc` waits for, each if it has to; which they are. The one that failed, and why.
async fn build(
    e: &Engine,
    svc: &Service,
    path: &std::path::Path,
) -> Result<Vec<String>, (String, Error)> {
    let mut built = Vec::new();
    for need in svc.needs.iter().filter(|n| n.when != When::Lazy) {
        if e.is_task(&need.name) {
            e.wake(&need.name, cause(path))
                .await
                .map_err(|err| (need.name.clone(), err))?;
            built.push(need.name.clone());
        }
    }
    Ok(built)
}

/// The old one goes on, and says that it is the old one until the next that is built takes its place.
fn behind(
    e: &Engine,
    (name, run): (&str, u64),
    path: &std::path::Path,
    (task, err): (&str, &Error),
) {
    tracing::warn!("\"{name}\" runs on as it was: {err}");
    let file = path.file_name().unwrap_or(path.as_os_str());
    let what = Condition {
        id: BEHIND.into(),
        level: Some(Level::Warn),
        title: format!(
            "runs as it was before {} was saved: {task} failed (doze logs {task})",
            file.to_string_lossy()
        ),
        detail: e.shown(task).text(err.to_string()),
        fix: None,
        doc: None,
    };
    let fx = e.update(|c| c.m.report(name, run, FROM, vec![what]));
    e.run(fx);
}

/// Starts what failed because one of `back` could not be woken, and what failed because of that.
async fn bring_back(e: &Engine, mut back: Vec<String>, path: &std::path::Path) {
    while let Some(on) = back.pop() {
        for name in e.update(|c| waited_for(c, &on)) {
            tracing::info!("\"{name}\" failed for want of \"{on}\", which is back");
            if e.wake(&name, cause(path)).await.is_ok() {
                back.push(name);
            }
        }
    }
}

/// Those whose last start failed because `on` could not be woken. Taken, so that each is tried once.
fn waited_for(c: &mut Core, on: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (name, live) in &mut c.live {
        let failed = c.m.table().state(name) == Some(State::Failed);
        if failed && live.saves.failed_on.as_deref() == Some(on) {
            live.saves.failed_on = None;
            out.push(name.clone());
        }
    }
    out
}

#[cfg(all(test, unix))]
#[path = "saved_tests.rs"]
mod tests;
