//! Blocks held still while somebody copies their data, or replaces it (the `hold` op): stopped, with what uses them, and
//! kept so for as long as the one who asked is there. The hold is a stream, so it ends with its client, killed or not;
//! `release` ends it too, and answers when all is as it was. A client that is stopped where it stands (Ctrl-Z) keeps its
//! stream open and does nothing: one that copies and says nothing for [`SILENT_FOR`] loses its hold, and finds that out
//! when it goes on. One that replaces keeps it, for its half of the new data is there; who it is is said to whoever looks.
//!
//! | Step                                                   | When it fails                                     |
//! |--------------------------------------------------------|---------------------------------------------------|
//! | each name is claimed, as for a reset                   | nothing was stopped: what holds it is said        |
//! | no task is at work on the data                         | the same                                          |
//! | what uses the data stops, then the blocks              | all of it goes back                               |
//! | to replace: the containers go, their volumes stay      | the same                                          |
//! | **held**: the client copies                            |                                                   |
//! | a restore that was cut short is undone (`restores.rs`) | said; the block does not start until it is undone |
//! | all are on again, and what was awake is woken          | said                                              |

use crate::Daemon;
use crate::container::{Asked, ContainerPlanner};
use crate::reset_note::Place;
use crate::session::{Writer, reply, send};
use crate::unary::failed;
use crate::work::Claim;
use doze_backup::note::Barred;
use doze_control::{Request, Response, fault};
use doze_engine::{Cause, State};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{oneshot, watch};

/// How long who copies may say nothing. It says `holding` far more often.
const SILENT_FOR: Duration = Duration::from_secs(120);

/// How the holds of this daemon are ended, by their word.
#[derive(Debug, Default)]
pub(crate) struct Holds(Mutex<(u64, BTreeMap<String, Ending>)>);

#[derive(Debug, Clone)]
struct Ending {
    /// Told `true`, it ends.
    go: Arc<watch::Sender<bool>>,
    /// Told whenever who has it says that it is there.
    there: Arc<watch::Sender<()>>,
    /// What was put back, once it is.
    done: watch::Receiver<Option<Response>>,
}

impl Holds {
    fn add(&self, ending: Ending) -> String {
        let mut all = crate::lock(&self.0);
        all.0 += 1;
        let word = all.0.to_string();
        all.1.insert(word.clone(), ending);
        word
    }

    fn get(&self, word: &str) -> Option<Ending> {
        crate::lock(&self.0).1.get(word).cloned()
    }

    fn remove(&self, word: &str) {
        crate::lock(&self.0).1.remove(word);
    }
}

/// Ends its hold when the stream does.
struct WhileOpen(Arc<watch::Sender<bool>>);

impl Drop for WhileOpen {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

/// The `hold` op's stream.
pub(crate) async fn hold(d: &Daemon, w: &Writer, req: &Request) -> Result<(), String> {
    let Some(inside) = d.inner.door.enter() else {
        return Err(crate::share::LEAVING.into());
    };
    let (go, mut goes) = watch::channel(false);
    let (tell, done) = watch::channel(None);
    let go = Arc::new(go);
    let (there, mut speaks) = watch::channel(());
    let mut over = done.clone();
    let word = d.inner.holds.add(Ending {
        go: go.clone(),
        there: Arc::new(there),
        done,
    });
    let _open = WhileOpen(go);
    let (say, held) = oneshot::channel();
    let (owned, names, replaces, its) = (d.clone(), req.names.clone(), req.wipe, word.clone());
    let who = req.input.clone();
    // A task of its own: a stream that ends is dropped where it stands, and what was stopped is to be woken.
    doze_os::task::spawn(async move {
        let _inside = inside;
        match Held::take(&owned, &names, replaces, &who).await {
            Err(why) => drop(say.send(Err(why))),
            Ok(held) => {
                let _ = say.send(Ok(held.awake.clone()));
                tokio::select! {
                    _ = goes.wait_for(|go| *go) => {}
                    () = silent(&mut speaks), if !replaces => {
                        crate::say::say(format_args!("{who} says nothing any more: what it held still goes on"));
                    }
                }
                tell.send_replace(Some(held.put_back(&owned).await));
            }
        }
        owned.inner.holds.remove(&its);
    });
    let awake = held.await.map_err(|e| e.to_string())??;
    let said = Response {
        ok: true,
        lines: awake,
        result: word,
        ..Response::default()
    };
    let sent = send(w, &reply(req.id, said)).await;
    sent.map_err(|e| e.to_string())?;
    // Its end is how the client learns that it holds nothing any longer.
    let _ = over.wait_for(Option::is_some).await;
    Ok(())
}

/// Ends once who holds has said nothing for long. The clock of a machine that sleeps stands still.
async fn silent(speaks: &mut watch::Receiver<()>) {
    while let Ok(Ok(())) = tokio::time::timeout(SILENT_FOR, speaks.changed()).await {}
}

/// The `holding` op.
pub(crate) fn holding(d: &Daemon, word: &str) -> Response {
    let Some(ending) = d.inner.holds.get(word) else {
        return failed("nothing is held by that word", fault::NOT_FOUND);
    };
    ending.there.send_replace(());
    Response {
        ok: true,
        ..Response::default()
    }
}

/// The `release` op.
pub(crate) async fn release(d: &Daemon, word: &str) -> Response {
    let Some(mut ending) = d.inner.holds.get(word) else {
        return failed("nothing is held by that word", fault::NOT_FOUND);
    };
    ending.go.send_replace(true);
    let done = ending.done.wait_for(Option::is_some).await;
    let said = done.ok().and_then(|r| r.clone());
    said.unwrap_or_else(|| failed("what was held was not put back", ""))
}

/// Why `name` does not wake, when somebody holds it.
pub(crate) fn kept(d: &Daemon, name: &str) -> Option<String> {
    let who = Some(d.kept_off().by(name)).filter(|by| !by.is_empty())?;
    let block = d.container(name);
    let its = block.as_ref().map(|p| p.want().container.as_str());
    // A restore that is at the data says more of itself.
    if let Some(Barred::Busy(why)) = Place::of(&d.engine().stack()).half_restored(name, its) {
        return Some(format!("{name} is kept asleep: {why}"));
    }
    let pid = who.rsplit_once(", pid ").and_then(|(_, n)| n.parse().ok());
    Some(match pid {
        Some(pid) if doze_os::identity::stopped(pid) => format!(
            "{name} is kept asleep by {who}, which is stopped (Ctrl-Z): `fg` in its terminal continues it, or `kill -9 {pid}` ends it"
        ),
        _ => format!("{name} is kept asleep by {who} until it is done"),
    })
}

/// Blocks that are held.
struct Held {
    names: Vec<String>,
    /// What was awake, in the order it was stopped.
    awake: Vec<String>,
    /// What this turned off.
    off: Vec<String>,
    containers: Vec<Arc<ContainerPlanner>>,
    claims: Vec<Claim>,
}

impl Held {
    /// Nothing of `names` runs once this answers, and nothing that uses them.
    async fn take(d: &Daemon, names: &[String], replaces: bool, who: &str) -> Result<Held, String> {
        let doing = if replaces { "restored" } else { "backed up" };
        let e = d.engine();
        // A shared container is held where it runs; here it is what uses it that stops.
        let here = |n: &&String| e.get(n).is_some() || d.inner.uses.contains_key(n.as_str());
        if let Some(none) = names.iter().find(|n| !here(n)) {
            return Err(format!("{none} is not here now: try again"));
        }
        let mut held = Held {
            names: names.to_vec(),
            awake: Vec::new(),
            off: Vec::new(),
            containers: names.iter().filter_map(|n| d.container(n)).collect(),
            claims: Vec::new(),
        };
        for name in names {
            for n in crate::data::awake(d, name) {
                if !held.awake.contains(&n) && !names.contains(&n) {
                    held.awake.push(n);
                }
            }
        }
        // What uses the data first: it may write its last on its way out.
        for n in held.awake.iter().chain(names) {
            let claim = d.claim(n, doing)?;
            claim.is_by(who);
            held.claims.push(claim);
        }
        at_work(d, names)?;
        let up = |n: &&String| crate::data::awake(d, n).contains(n);
        held.awake.extend(names.iter().filter(up).cloned());
        match held.stop(d, names, replaces).await {
            Ok(()) => Ok(held),
            Err(why) => {
                let back = held.put_back(d).await;
                Err(match back.result.is_empty() {
                    true => why,
                    false => format!("{why}. {}", back.result),
                })
            }
        }
    }

    async fn stop(&mut self, d: &Daemon, names: &[String], replaces: bool) -> Result<(), String> {
        let e = d.engine();
        let mut all = self.awake.clone();
        all.extend(names.iter().filter(|n| !self.awake.contains(n)).cloned());
        for n in all
            .iter()
            .filter(|n| !d.inner.uses.contains_key(n.as_str()))
        {
            // Turned off already, it is left so.
            if e.get(n).is_none_or(|i| i.off) {
                continue;
            }
            if let Some(c) = self.claims.iter().find(|c| c.is_of(n)) {
                c.keeps_off();
            }
            self.off.push(n.clone());
            let stopping = |why: String| format!("stopping {n}: {why}");
            e.set_off(n, true)
                .await
                .map_err(|err| stopping(err.to_string()))?;
            crate::container::after_verb(e, &d.inner.containers.now(), n, Asked::Off)
                .await
                .map_err(stopping)?;
        }
        let containers = self.containers.clone();
        d.heavy(move || {
            for c in &containers {
                c.hold();
                if replaces {
                    c.remove_there()?;
                }
            }
            Ok::<(), String>(())
        })
        .await??;
        if replaces {
            for n in names {
                crate::container::for_modules::remove_owned_by(d.module(n)).await;
            }
        }
        Ok(())
    }

    /// All of it as it was: what a restore left half done first. `lines`: what is awake; `result`: what is not, and why.
    async fn put_back(self, d: &Daemon) -> Response {
        let mut problems = crate::restores::settle(d, &self.names, &self.containers).await;
        for c in &self.containers {
            c.let_go();
        }
        let e = d.engine();
        for n in &self.off {
            if let Err(err) = e.set_off(n, false).await {
                problems.push(format!("{n} is still turned off: {err}"));
            }
        }
        drop(self.claims);
        let mut lines = Vec::new();
        // What is used before what uses it.
        for n in self.awake.iter().rev() {
            match woken(d, n).await {
                Ok(()) => lines.push(n.clone()),
                Err(err) => problems.push(format!("{n} did not wake: {err}")),
            }
        }
        Response {
            ok: true,
            lines,
            result: problems.join(". "),
            ..Response::default()
        }
    }
}

/// `name` awake. What uses a shared container whose data is new is stopped once more on its way up, and started again after
/// its tasks (`crate::share`), so a start that ends in that is no failure yet.
async fn woken(d: &Daemon, name: &str) -> Result<(), doze_engine::Error> {
    let shares = || {
        let all = &d.inner.uses;
        all.keys()
            .any(|s| d.engine().stack().users_of(s).iter().any(|n| n == name))
    };
    let mut tries = if shares() { 4 } else { 1 };
    loop {
        tries -= 1;
        match d.engine().wake(name, Cause::Command).await {
            Ok(_) => return Ok(()),
            Err(err) if tries == 0 => return Err(err),
            Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
        }
    }
}

/// Refuses while a task is at work on the data of one of `names`: what it did would be in the copy in part.
fn at_work(d: &Daemon, names: &[String]) -> Result<(), String> {
    let e = d.engine();
    for name in names {
        let busy = |t: &String| {
            let state = e.get(t).map(|i| i.state);
            matches!(state, Some(State::Active | State::Idle | State::Booting))
        };
        if let Some(task) = e.tasks_needing(name).iter().find(|t| busy(t)) {
            return Err(format!(
                "the task {task} is at work on {name}: wait until it is done (`doze logs -f {task}`)"
            ));
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "hold_tests.rs"]
mod tests;
