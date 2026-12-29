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
//!
//! An `env_file` is looked at in the same way whether or not the block has `watch`, for a program reads its variables only
//! when it is started. A save of it counts when a variable has another value than the program got ([`crate::env_file`]).

use crate::engine::{Core, Engine};
use crate::env_file::{self, Given};
use crate::error::Error;
use crate::events::Cause;
use crate::own_files::{Next, Own, What};
use crate::saved_since::{Moves, Read};
use crate::stack::{Kind, Service, When};
use crate::state::State;
use crate::watch::{Moved, One, React, Set, Watching};
use doze_module_proto::msg::health::{Condition, Level};
use std::collections::{BTreeMap, BTreeSet};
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
    /// The files that moved and were not acted on so far.
    again: BTreeMap<PathBuf, Moves>,
    /// What it needs that could not be woken, of its last start.
    failed_on: Option<String>,
    /// When its latest start read the files.
    read: Read,
    /// What its program got of its `env_file`.
    given: Given,
    /// What it does to its files itself.
    own: Own,
}

impl Saves {
    /// `one` moved, or is to be looked at again.
    fn moved(&mut self, one: One) {
        let moves = self.again.entry(one.path).or_default();
        moves.times += 1;
        moves.place = moves.place.take().or(one.place);
        let at = one.first.filter(|at| self.own.is_since_the_start(*at));
        moves.first = moves.first.or(at);
    }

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

    /// Its program is started with these of its `env_file`.
    pub(crate) fn given(&mut self, vars: BTreeMap<String, String>) {
        self.given = Given(Some(vars));
    }

    /// Nothing of it runs any more: from now on it writes nothing.
    pub(crate) fn ended(&mut self) {
        self.own.ends(Instant::now());
    }

    /// A person starts it, or stops it: how its files changed before says nothing of what comes.
    pub(crate) fn forgive(&mut self) {
        self.own.forgive();
    }
}

impl Engine {
    /// The watched files of `name` that changed since it was started, and that restart nothing because its own programs have
    /// them open for writing.
    pub fn open_files(&self, name: &str) -> Vec<PathBuf> {
        let open = |c: &mut Core| c.live.get(name).map(|l| l.saves.own.open());
        self.update(open).unwrap_or_default()
    }
}

/// A person asked for `name`.
pub(crate) fn asked_for(e: &Engine, name: &str) {
    e.update(|c| {
        if let Some(l) = c.live.get_mut(name) {
            l.saves.forgive();
        }
    });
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
        saves.given = Given(None);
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
            if let Some(w) = &l.saves.watching {
                w.starts();
            }
            // They stay counted: the program may have read what was there between two of them.
            for moves in l.saves.again.values_mut() {
                moves.first = None;
            }
        }
    });
}

/// Its start is over, however it went: what was saved meanwhile is acted on now. What it was given of its `env_file` is
/// compared with that in any case, for a program may write it and end before the first look at the files, which comes late on a
/// busy machine.
pub(crate) fn start_is_over(e: &Engine, name: &str) {
    let watched = |c: &mut Core| Some(c.live.get(name)?.saves.watching.is_some());
    if e.update(watched) != Some(true) {
        return;
    }
    let env_file = e.service(name).ok().and_then(|svc| looked_at(e, &svc).1);
    let pid = pid(e, name);
    let wrote = pid.and_then(doze_os::meters::wrote);
    let some = e.update(|c| {
        let saves = &mut c.live.get_mut(name)?.saves;
        saves.own.is_over(Instant::now(), wrote);
        if pid.is_none() {
            saves.ended();
        }
        if let Some(file) = env_file.filter(|_| saves.given.0.is_some())
            && !saves.again.contains_key(&file)
        {
            saves.moved(now(file));
        }
        (!saves.busy && !saves.again.is_empty()).then_some(())
    });
    if some.is_some() {
        doze_os::task::spawn(saved(e.clone(), name.to_owned(), Vec::new()));
    }
}

/// `path`, to be looked at now.
fn now(path: PathBuf) -> One {
    One {
        path,
        first: Some(Instant::now()),
        place: None,
    }
}

/// The program that runs now.
fn pid(e: &Engine, name: &str) -> Option<u32> {
    e.update(|c| c.handles.get(&c.m.unit(name)?)?.pids().first().copied())
}

/// The files that `svc` is watched for, and its `env_file` when that is not one of them.
fn looked_at(e: &Engine, svc: &Service) -> (Vec<Set>, Option<PathBuf>) {
    let sets = crate::tasks::watch_sets(&e.stack(), svc);
    let env_file = env_file::beside_watch(&sets, svc);
    (sets, env_file)
}

fn look_at(e: &Engine, svc: &Service) -> Option<Watching> {
    let (mut sets, env_file) = looked_at(e, svc);
    sets.extend(env_file.as_deref().and_then(env_file::set));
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
async fn saved(e: Engine, name: String, paths: Moved) {
    let mine = e.update(|c| {
        let starting = c.m.starting(&name);
        let Some(saves) = c.live.get_mut(&name).map(|l| &mut l.saves) else {
            return false;
        };
        if saves.watching.is_none() {
            return false;
        }
        paths.into_iter().for_each(|one| saves.moved(one));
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
fn again(e: &Engine, name: &str) -> Option<BTreeMap<PathBuf, Moves>> {
    e.update(|c| {
        let saves = &mut c.live.get_mut(name)?.saves;
        saves.busy = !saves.again.is_empty();
        saves.busy.then(|| std::mem::take(&mut saves.again))
    })
}

/// What is to be done about the files that `changed`.
async fn decide(e: &Engine, name: &str, mut changed: BTreeMap<PathBuf, Moves>) -> Next {
    let Ok(svc) = e.service(name) else {
        return Next::Nothing;
    };
    let inputs = crate::tasks::task_sets(&e.stack(), &svc);
    let env_file = looked_at(e, &svc).1;
    let env_file = env_file.and_then(|f| changed.remove(&f).map(|moves| (f, moves)));
    let read = e.update(|c| Some(c.live.get(name)?.saves.read.clone()));
    let read = read.unwrap_or_default();
    let pid = pid(e, name);
    let looked = move || {
        let (mut new, old) = crate::saved_since::unread(changed, &read, &inputs);
        // What a program of it has open for writing is its own, and nothing that it lacks.
        let files = new.keys().map(PathBuf::as_path);
        let open = pid.map_or_else(BTreeSet::new, |pid| doze_os::meters::writes_to(pid, files));
        new.retain(|file, _| !open.contains(file));
        // Never a pipe: reading it would take from the program what somebody writes for it.
        let vars = env_file.and_then(|(f, moves)| {
            let text = doze_os::dotenv::text_of(&f).ok()?;
            let change =
                crate::saved_since::change(&f, moves, What::Variables(String::new(), None));
            Some((f, text, change))
        });
        (new, (old, open), vars, pid.and_then(doze_os::meters::wrote))
    };
    let Ok((mut new, (old, open), vars, wrote)) = doze_os::task::blocking(looked).await else {
        return Next::Nothing;
    };
    let next = e.update(|c| {
        let saves = &mut c.live.entry(name.to_owned()).or_default().saves;
        let own = &mut saves.own;
        old.iter().for_each(|p| own.has_read(p));
        open.into_iter().for_each(|p| own.has_open(p));
        if let (Some((file, text, mut change)), Kind::Process(spec)) = (vars, &svc.kind) {
            match saves.given.other_in(spec, &text) {
                None => own.has_read(&file),
                Some((names, print)) => {
                    change.what = What::Variables(names, Some(print));
                    new.insert(file, change);
                }
            }
        }
        own.next(&new, wrote)
    });
    let restarts = matches!(next, Next::Restart(_));
    for (file, change) in new.iter().filter(|_| restarts) {
        if let What::Variables(names, _) = &change.what {
            let shown = file.display();
            tracing::info!("\"{name}\": {shown} has other variables now ({names})");
        }
    }
    if !restarts {
        say_held(e, name);
    }
    next
}

/// Has `name` say which of its files are held, or no more: as conditions, or, when nothing runs that could have one, with
/// why it failed.
fn say_held(e: &Engine, name: &str) {
    let run = e.run_of(name);
    let fx = e.update(|c| {
        let own = &c.live.get(name)?.saves.own;
        let Some(run) = run else {
            for (starts, more) in own.besides() {
                c.m.failed_besides(name, starts, more.as_deref());
            }
            return None;
        };
        let said = own.behind(name);
        let titles: Vec<String> = said.iter().map(|s| s.title.clone()).collect();
        Some((c.m.report(name, run, HELD, said), titles.join("; ")))
    });
    if let Some((fx, titles)) = fx.filter(|(fx, _)| !fx.is_empty()) {
        if !titles.is_empty() {
            tracing::warn!("\"{name}\" {titles}");
        }
        e.run(fx);
    }
}

/// These `files` restart `name` no more by themselves. After its wait each is looked at again, unless it changes meanwhile
/// or `name` is started.
fn hold(e: &Engine, name: &str, files: Vec<(PathBuf, Option<(Duration, u64)>)>) {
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
                saved(e, name, vec![now(path)]).await;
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
            if !moved(e, &svc) {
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

/// Whether files moved while `name` was built that its tasks may read, which its `env_file` is not: that is left for the
/// start.
fn moved(e: &Engine, svc: &Service) -> bool {
    let env_file = looked_at(e, svc).1;
    e.update(|c| {
        let Some(l) = c.live.get_mut(&svc.name) else {
            return false;
        };
        let saves = &mut l.saves;
        let all = saves.again.len();
        saves.again.retain(|p, _| {
            let is_env_file = Some(p) == env_file.as_ref();
            if !is_env_file {
                saves.own.changed_before_the_start(p);
            }
            is_env_file
        });
        saves.again.len() < all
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

#[cfg(all(test, unix))]
#[path = "saved_tests.rs"]
mod tests;
