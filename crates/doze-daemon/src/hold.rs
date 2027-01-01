//! Blocks held still while somebody copies their data, or replaces it (the `hold` op): stopped, with what uses them, and
//! kept so for as long as the one who asked is there. The hold is a stream, so it ends with its client, killed or not;
//! `release` ends it too, and answers when all is as it was. A client that is stopped where it stands (Ctrl-Z) keeps its
//! stream open and does nothing: one that copies and says nothing for [`SILENT_FOR`] loses its hold, and finds that out
//! when it goes on. One that replaces keeps it, for its half of the new data is there; who it is is said to whoever looks.
//!
//! A client that is gone is seen a moment later than it goes, and then what it left is put right. Whoever wakes a block
//! meanwhile, or wants to hold it, waits for that ([`over`]): only one that is there is named as what keeps it asleep.
//!
//! | Step                                                   | When it fails                                     |
//! |--------------------------------------------------------|---------------------------------------------------|
//! | each name is claimed, as for a reset                   | nothing was stopped: what holds it is said        |
//! | no task is at work on the data                         | the same                                          |
//! | to copy: no first start of a container runs            | the same                                          |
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
use doze_os::identity::{self, Presence};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{oneshot, watch};

/// How long who copies may say nothing. It says `holding` far more often.
const SILENT_FOR: Duration = Duration::from_secs(120);

/// How long a wake waits until what somebody left, who is gone, is put right. Old data may take longer to put back.
const PUT_RIGHT: Duration = Duration::from_secs(20);

/// How the holds of this daemon are ended, by their word.
#[derive(Debug, Default)]
pub(crate) struct Holds(Mutex<(u64, BTreeMap<String, Ending>)>);

/// How a hold comes to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// It has not.
    Stays,
    /// Who has it said that it is done.
    Released,
    /// Who has it is gone without a word.
    Lost,
}

/// What doze does when somebody who only copied is gone.
const CLEARING_UP: &str = "clearing up after a stopped backup";

#[derive(Debug, Clone)]
struct Ending {
    who: Arc<Who>,
    replaces: bool,
    go: Arc<watch::Sender<End>>,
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

    /// What doze does, when who had the hold of that word is gone, and it is not over yet.
    pub(crate) fn left(&self, word: &str) -> Option<&'static str> {
        self.get(word)?.left()
    }

    fn remove(&self, word: &str) {
        crate::lock(&self.0).1.remove(word);
    }
}

/// Who holds, as it says of itself: `doze backup, pid 123`.
#[derive(Debug)]
struct Who {
    said: String,
    pid: Option<u32>,
    /// What tells its process from a later one that was given its number.
    mark: Option<String>,
}

impl Who {
    fn of(said: &str) -> Who {
        let pid = said.rsplit_once(", pid ").and_then(|(_, n)| n.parse().ok());
        Who {
            said: said.to_owned(),
            pid,
            mark: pid.and_then(identity::mark),
        }
    }

    /// Its process is there no longer. In doubt it is, and so where the system tells no process from another.
    fn gone(&self) -> bool {
        let (Some(pid), Some(was)) = (self.pid, &self.mark) else {
            return false;
        };
        // Whoever reaches this daemon is this user, so another's process is a later one.
        identity::presence(pid) != Presence::Here
            || identity::mark(pid).is_some_and(|now| now != *was)
    }
}

impl Ending {
    /// It ends, or is about to: its client let go, or is gone.
    fn begun(&self) -> bool {
        *self.go.borrow() != End::Stays || self.who.gone()
    }

    /// What doze does now that its client is gone; `None`: it is not.
    fn left(&self) -> Option<&'static str> {
        let go = *self.go.borrow();
        let lost = go == End::Lost || (go == End::Stays && self.who.gone());
        lost.then_some(match self.replaces {
            true => doze_backup::PUTTING_BACK,
            false => CLEARING_UP,
        })
    }
}

/// Ends its hold when the stream does.
struct WhileOpen(Arc<watch::Sender<End>>);

impl Drop for WhileOpen {
    fn drop(&mut self) {
        self.0.send_if_modified(|go| {
            let stays = *go == End::Stays;
            if stays {
                *go = End::Lost;
            }
            stays
        });
    }
}

/// The `hold` op's stream.
pub(crate) async fn hold(d: &Daemon, w: &Writer, req: &Request) -> Result<(), String> {
    let Some(inside) = d.inner.door.enter() else {
        return Err(crate::share::leaving(d).into());
    };
    let (go, mut goes) = watch::channel(End::Stays);
    let (tell, done) = watch::channel(None);
    let go = Arc::new(go);
    let (there, mut speaks) = watch::channel(());
    let mut over = done.clone();
    let who = Arc::new(Who::of(&req.input));
    let word = d.inner.holds.add(Ending {
        who: who.clone(),
        replaces: req.wipe,
        go: go.clone(),
        there: Arc::new(there),
        done,
    });
    let _open = WhileOpen(go);
    let (say, held) = oneshot::channel();
    let (owned, names, replaces, its) = (d.clone(), req.names.clone(), req.wipe, word.clone());
    // A task of its own: a stream that ends is dropped where it stands, and what was stopped is to be woken.
    doze_os::task::spawn(async move {
        let _inside = inside;
        match Held::take(&owned, &names, replaces, (&who.said, &its)).await {
            Err(why) => drop(say.send(Err(why))),
            Ok(held) => {
                let _ = say.send(Ok((held.awake.clone(), held.killed.clone())));
                tokio::select! {
                    _ = goes.wait_for(|go| *go != End::Stays) => {
                        // Whoever looks at the stack hears what goes on now.
                        owned.engine().nudge();
                    }
                    () = silent(&mut speaks), if !replaces => {
                        crate::say::say(format_args!("{} says nothing any more: what it held still goes on", who.said));
                    }
                }
                tell.send_replace(Some(held.put_back(&owned).await));
            }
        }
        owned.inner.holds.remove(&its);
    });
    let (awake, notes) = held.await.map_err(|e| e.to_string())??;
    let said = Response {
        ok: true,
        lines: awake,
        notes,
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
    ending.go.send_replace(End::Released);
    let done = ending.done.wait_for(Option::is_some).await;
    let said = done.ok().and_then(|r| r.clone());
    said.unwrap_or_else(|| failed("what was held was not put back", ""))
}

/// `name` was found turned off, and is to be looked at once more: who held it is gone or lets go, and this waited until all
/// was put right. Nothing is let go of here: that is the hold's own to do, once the data is whole. `false`: somebody is
/// there who holds it, a person turned it off, or it takes too long.
pub(crate) async fn over(d: &Daemon, name: &str) -> bool {
    let Some(mut ending) = d.inner.holds.get(&d.kept_off().word(name)) else {
        // It ended since.
        return d.engine().get(name).is_some_and(|i| !i.off);
    };
    if !ending.begun() {
        return false;
    }
    // Its end without an answer is one too.
    let done = ending.done.wait_for(Option::is_some);
    tokio::time::timeout(PUT_RIGHT, done).await.is_ok()
}

/// Why `name` does not wake, when somebody holds it.
pub(crate) fn kept(d: &Daemon, name: &str) -> Option<String> {
    let kept_off = d.kept_off();
    let who = Some(kept_off.by(name)).filter(|by| !by.is_empty())?;
    if let Some(does) = kept_off.left(name) {
        return Some(format!(
            "{name} is kept asleep: doze is {does}; try again in a moment"
        ));
    }
    let block = d.container(name);
    let its = block.as_ref().map(|p| p.want().container.as_str());
    // A restore that is at the data says more of itself.
    if let Some(Barred::Busy(why)) = Place::of(&d.engine().stack()).half_restored(name, its) {
        return Some(format!("{name} is kept asleep: {why}"));
    }
    let pid = who.rsplit_once(", pid ").and_then(|(_, n)| n.parse().ok());
    Some(match pid {
        Some(pid) if identity::stopped(pid) => format!(
            "{name} is kept asleep by {who}, which is stopped (Ctrl-Z): `fg` in its terminal continues it, or `kill -9 {pid}` ends it"
        ),
        _ => format!("{name} is kept asleep by {who} until it is done"),
    })
}

/// What a backup says of data that a killed program left.
fn left_by_a_kill(block: &str, why: &str) -> String {
    format!(
        "{block} did not stop by itself ({why}): this is its data as a crash leaves it, and it may lack what was written last"
    )
}

/// Blocks that are held.
pub(crate) struct Held {
    names: Vec<String>,
    /// What was awake, in the order it was stopped.
    awake: Vec<String>,
    /// What this turned off.
    off: Vec<String>,
    containers: Vec<Arc<ContainerPlanner>>,
    claims: Vec<Claim>,
    /// Whose data a program left that had to be killed, a sentence each.
    killed: Vec<String>,
}

impl Held {
    /// Nothing of `names` runs once this answers, and nothing that uses them.
    /// `by`: who asks, and the word of its hold.
    pub(crate) async fn take(
        d: &Daemon,
        names: &[String],
        replaces: bool,
        by: (&str, &str),
    ) -> Result<Held, String> {
        // What another left who is gone, first.
        for n in names {
            let _ = over(d, n).await;
        }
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
            killed: Vec::new(),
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
            claim.is_by(by);
            held.claims.push(claim);
        }
        at_work(d, names)?;
        if !replaces {
            sets_up(&held.containers).await?;
        }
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
            // Turned off already, it is left so. Whoever did may have gone before it ended.
            if e.get(n).is_none_or(|i| i.off) {
                e.ended(n).await;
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
        let own = names.iter().filter_map(|n| Some((n, e.killed_at_stop(n)?)));
        self.killed
            .extend(own.map(|(n, why)| left_by_a_kill(n, &why)));
        let containers = self.containers.clone();
        let killed = doze_os::task::apart("look", move || {
            let mut killed = Vec::new();
            for c in &containers {
                c.hold();
                if c.was_killed() {
                    let why = "its container was killed (SIGKILL) as it stopped";
                    killed.push(left_by_a_kill(&c.want().block, why));
                }
                if replaces {
                    c.remove_there()?;
                }
            }
            Ok::<_, String>(killed)
        });
        self.killed.extend(killed.await??);
        if replaces {
            for n in names {
                crate::container::for_modules::remove_owned_by(d.module(n)).await;
            }
        }
        Ok(())
    }

    /// All of it as it was: what a restore left half done first. `lines`: what is awake; `result`: what is not, and why.
    pub(crate) async fn put_back(self, d: &Daemon) -> Response {
        let mut problems = crate::restores::settle(d, &self.names, &self.containers).await;
        for c in &self.containers {
            c.let_go();
            c.resumes(true);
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
        // A later start of one that did not wake asks as ever.
        self.containers.iter().for_each(|c| c.resumes(false));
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

/// Refuses while the first start of one of them runs: a stop would cut it, and a copy of a part is of no use.
pub(crate) async fn sets_up(all: &[Arc<ContainerPlanner>]) -> Result<(), String> {
    let all = all.to_vec();
    let look = move || {
        let busy = all.iter().find(|c| c.sets_up());
        if busy.is_none() {
            all.iter().for_each(|c| c.is_copied());
        }
        busy.map(|c| not_yet(&c.want().block))
    };
    match doze_os::task::apart("look", look).await? {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Why a block whose first start runs is not copied.
fn not_yet(block: &str) -> String {
    format!("{block} has not finished its first start: wait for it, or leave it out")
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

#[cfg(test)]
mod who_tests {
    use super::Who;

    #[test]
    fn a_later_process_with_the_number_of_one_that_held_is_not_it() {
        let mine = format!("doze restore, pid {}", std::process::id());
        let mut who = Who::of(&mine);
        assert!(who.mark.is_some() && !who.gone());
        who.mark = Some("another".into());
        assert!(who.gone());
        // It says nothing to go by: it is taken to be there.
        assert!(!Who::of("somebody").gone());
    }
}

#[cfg(all(test, unix))]
#[path = "hold_tests.rs"]
mod tests;
