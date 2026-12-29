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
//! The files are looked at from the start of an app to its end without a gap, also while a save replaces it. So one that is
//! saved while it stops or starts is acted on when it is ready, unless the new program was started from it already
//! ([`crate::saved_since`]). What the program writes itself must not restart it for ever ([`crate::own_files`]).

use crate::engine::{Core, Engine};
use crate::error::Error;
use crate::events::Cause;
use crate::own_files::{Next, Own};
use crate::saved_since::Read;
use crate::stack::{Service, When};
use crate::state::State;
use crate::watch::{React, Watching};
use doze_module_proto::msg::health::{Condition, Level};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How often a build is run again because files moved meanwhile. A person who saves twice is followed; a build that writes
/// what is watched each time is not followed for ever.
const ROUNDS: usize = 3;

/// The condition of one that runs on after a build that failed, and whose report it is.
const BEHIND: &str = "behind_the_files";
const FROM: &str = "watch";

/// Whose report it is that a file of its own is held.
const HELD: &str = "own_files";

/// What is known of the files of one instance.
#[derive(Debug, Default)]
pub(crate) struct Saves {
    /// The look at them; `None`: not watched.
    watching: Option<Watching>,
    /// A save is being acted on.
    busy: bool,
    /// The one that runs is being replaced for a save: that it stops does not end the look.
    replacing: bool,
    /// The files that moved and were not acted on so far, each with when it did last.
    again: BTreeMap<PathBuf, Instant>,
    /// What it needs that could not be woken, of its last start.
    failed_on: Option<String>,
    /// When its latest start read the files.
    read: Read,
    /// What it does to its files itself.
    own: Own,
}

impl Saves {
    /// Not watched any more: it is stopped, or was put to sleep.
    pub(crate) fn end(&mut self) {
        self.watching = None;
        self.replacing = false;
        self.again.clear();
        self.failed_on = None;
    }

    /// The program that ran is gone, or about to be: not watched any more, unless a new one takes its place.
    pub(crate) fn stops(&mut self) {
        if !self.replacing {
            self.end();
        }
    }

    /// Its start could not wake `need`.
    pub(crate) fn failed_on(&mut self, need: &str) {
        self.failed_on = Some(need.to_owned());
    }
}

/// A start of `svc` begins: what is saved from now on counts, should it fail.
pub(crate) fn starts(e: &Engine, svc: &Service) {
    e.update(|c| {
        let saves = &mut c.live.entry(svc.name.clone()).or_default().saves;
        saves.replacing = false;
        saves.failed_on = None;
        saves.read = Read {
            by_tasks: Some(SystemTime::now()),
            by_program: None,
        };
        saves.own.starts(Instant::now());
        if saves.watching.is_none() {
            saves.again.clear();
            saves.watching = look_at(e, svc);
        }
    });
}

/// Its program is started now: it reads every file as it is from here on.
pub(crate) fn runs(e: &Engine, name: &str) {
    e.update(|c| {
        if let Some(l) = c.live.get_mut(name) {
            l.saves.read.by_program = Some(SystemTime::now());
            l.saves.own.starts(Instant::now());
        }
    });
}

/// Its start is over, however it went: what was saved meanwhile is acted on now.
pub(crate) fn start_is_over(e: &Engine, name: &str) {
    let watched = |c: &mut Core| Some(c.live.get(name)?.saves.watching.is_some());
    if e.update(watched) != Some(true) {
        return;
    }
    let wrote = pid(e, name).and_then(doze_os::meters::wrote);
    let some = e.update(|c| {
        let saves = &mut c.live.get_mut(name)?.saves;
        saves.own.is_over(Instant::now(), wrote);
        (!saves.busy && !saves.again.is_empty()).then_some(())
    });
    if some.is_some() {
        doze_os::task::spawn(saved(e.clone(), name.to_owned(), Vec::new()));
    }
}

/// The program that runs now.
fn pid(e: &Engine, name: &str) -> Option<u32> {
    e.update(|c| c.handles.get(&c.m.unit(name)?)?.pids().first().copied())
}

fn look_at(e: &Engine, svc: &Service) -> Option<Watching> {
    let sets = crate::tasks::watch_sets(&e.stack(), svc);
    if sets.is_empty() {
        return None;
    }
    let (eng, name) = (e.clone(), svc.name.clone());
    // A task of its own: the hub's lock is held here, and what a save does ends this watching.
    let react: React = Box::new(move |paths| {
        doze_os::task::spawn(saved(eng.clone(), name.clone(), paths));
    });
    Some(e.watch_hub().watch(sets, react))
}

/// `paths` were saved: acted on now, or, while something is under way already, after it.
async fn saved(e: Engine, name: String, paths: Vec<(PathBuf, Instant)>) {
    let mine = e.update(|c| {
        let starting = c.m.starting(&name);
        let Some(saves) = c.live.get_mut(&name).map(|l| &mut l.saves) else {
            return false;
        };
        if saves.watching.is_none() {
            return false;
        }
        saves.again.extend(paths);
        if saves.busy || starting {
            return false;
        }
        saves.busy = true;
        true
    });
    // An app that is restarted for its own files is held by that; a person is followed for as long as they save.
    while mine && let Some(changed) = again(&e, &name) {
        match decide(&e, &name, changed).await {
            Next::Nothing => {}
            Next::Restart(path) => act(&e, &name, path).await,
            Next::Held(files) => hold(&e, &name, files),
        }
    }
}

/// What was saved since the last look at this. `None`: nothing, and nothing is acted on any more.
fn again(e: &Engine, name: &str) -> Option<BTreeMap<PathBuf, Instant>> {
    e.update(|c| {
        let saves = &mut c.live.get_mut(name)?.saves;
        saves.busy = !saves.again.is_empty();
        saves.busy.then(|| std::mem::take(&mut saves.again))
    })
}

/// What is to be done about the files that `changed`.
async fn decide(e: &Engine, name: &str, changed: BTreeMap<PathBuf, Instant>) -> Next {
    let Ok(svc) = e.service(name) else {
        return Next::Nothing;
    };
    let inputs = crate::tasks::task_sets(&e.stack(), &svc);
    let read = e.update(|c| Some(c.live.get(name)?.saves.read.clone()));
    let read = read.unwrap_or_default();
    let pid = pid(e, name);
    let looked = move || {
        let (new, old) = crate::saved_since::unread(changed, &read, &inputs);
        (new, old, pid.and_then(doze_os::meters::wrote))
    };
    let Ok((new, old, wrote)) = doze_os::task::blocking(looked).await else {
        return Next::Nothing;
    };
    e.update(|c| {
        let own = &mut c.live.entry(name.to_owned()).or_default().saves.own;
        old.iter().for_each(|p| own.has_read(p));
        own.next(&new, wrote)
    })
}

/// These `files` restart `name` no more by themselves, which that says of the first. After its wait each is looked at
/// again, unless it changes meanwhile or `name` is started.
fn hold(e: &Engine, name: &str, files: Vec<(PathBuf, Option<(Duration, u64)>)>) {
    if let Some(run) = e.run_of(name)
        && let Some((path, wait)) = files.first()
    {
        let said = crate::own_files::condition(name, path, wait.is_some());
        let fx = e.update(|c| c.m.report(name, run, HELD, vec![said]));
        if !fx.is_empty() {
            tracing::warn!(
                "\"{name}\" is not restarted at once for {}: it changes after each start",
                path.display()
            );
        }
        e.run(fx);
    }
    for (path, wait) in files {
        let Some((quiet, turn)) = wait else {
            continue;
        };
        let (e, name) = (e.clone(), name.to_owned());
        doze_os::task::spawn(async move {
            tokio::time::sleep(quiet).await;
            let due = e.update(|c| {
                let own = &mut c.live.get_mut(&name)?.saves.own;
                Some(own.wait_is_over(&path, turn))
            });
            if due == Some(true) {
                saved(e, name, vec![(path, Instant::now())]).await;
            }
        });
    }
}

/// Builds what `name` runs, then puts the new one in the place of the old one, then brings back what had failed for want
/// of it.
async fn act(e: &Engine, name: &str, path: PathBuf) {
    let Ok(svc) = e.service(name) else {
        return;
    };
    let mut back = Vec::new();
    if let Some(run) = e.run_of(name) {
        for _ in 0..ROUNDS {
            tracing::info!("\"{name}\": {} changed, building", path.display());
            match build(e, &svc, &path).await {
                Ok(built) => back = built,
                Err((task, err)) => return behind(e, (name, run), &path, (&task, &err)),
            }
            // The rest of it is left for the start: the program reads what is there then, and so do its tasks.
            if !moved(e, name) {
                break;
            }
        }
        // Somebody stopped it, or started it again, while it was built.
        if e.run_of(name) != Some(run) {
            return;
        }
        tracing::info!("\"{name}\": {} changed, restarting", path.display());
        replacing(e, name, true);
        if let Err(err) = e.stop_run(name, run, cause(&path)).await {
            replacing(e, name, false);
            tracing::warn!("restarting \"{name}\": {err}");
            return;
        }
        // Somebody stopped it for good while it stopped for this.
        if !e.update(|c| c.live.get(name).is_some_and(|l| l.saves.watching.is_some())) {
            return;
        }
    } else if !failed(e, name) {
        return;
    }
    let woken = e.wake(name, cause(&path)).await;
    replacing(e, name, false);
    match woken {
        Ok(_) => {
            back.push(name.to_owned());
            bring_back(e, back, &path).await;
        }
        Err(err) => tracing::warn!("restarting \"{name}\": {err}"),
    }
}

fn replacing(e: &Engine, name: &str, yes: bool) {
    e.update(|c| {
        if let Some(l) = c.live.get_mut(name) {
            l.saves.replacing = yes;
        }
    });
}

/// Whether files moved while `name` was built.
fn moved(e: &Engine, name: &str) -> bool {
    e.update(|c| {
        let saves = c.live.get_mut(name).map(|l| &mut l.saves);
        saves.is_some_and(|s| !std::mem::take(&mut s.again).is_empty())
    })
}

fn cause(path: &Path) -> Cause {
    Cause::Watch(path.to_string_lossy().into_owned())
}

/// Not running, and not because somebody wanted that.
fn failed(e: &Engine, name: &str) -> bool {
    e.get(name)
        .is_some_and(|i| matches!(i.state, State::Failed | State::Crashing) && !i.off)
}

/// Runs the tasks that `svc` waits for, each if it has to; which they are. The one that failed, and why.
async fn build(e: &Engine, svc: &Service, path: &Path) -> Result<Vec<String>, (String, Error)> {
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
fn behind(e: &Engine, (name, run): (&str, u64), path: &Path, (task, err): (&str, &Error)) {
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
async fn bring_back(e: &Engine, mut back: Vec<String>, path: &Path) {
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
