//! `truth.rs`'s tables, carried out: a thread that follows the engine's events for the stack's containers (and looks
//! at each one whenever it connects), a task that brings each one's two pictures together, and the look after a
//! sleep or an off.
//!
//! The thread dials only while the engine's daemon runs (`doze_containers_client::daemon_runs`): where launchd holds
//! the engine's socket a `connect` would start it. While the engine does not run, one lock file is looked at, every
//! 1 s at first and then up to every 30 s; nothing else wakes. A connection held keeps a running engine daemon up, as
//! the app's own and the stack's asleep containers (whose ports it listens on) already do; it starts no VM.
//!
//! What it hears is each container's phase ([`ContainerPlanner::heard`]): the one awake or asleep the stack says of
//! it. With the engine's daemon not running nothing of the engine runs, so every container is asleep (a connection to
//! its port starts the engine and wakes it); with the engine running and no connection to it (dropped, not yet
//! redialled) the phase is unknown, and said so. No file watch replaces the redial's look: the engine's lock is taken
//! by a process this one cannot hear from without a kernel watch (`unsafe` here), so the look stays, and the phase is
//! never the last one heard while it runs. One that a look did not learn is looked at again (`look_again.rs`).

use super::look_again::{Again, unknown};
use super::truth::{self, Asked, Fix, Heard, Seen};
use super::{ContainerPlanner, Containers};
use doze_containers_proto::control::{ContainerView, EventKind};
use doze_engine::State;
use doze_engine::events::Cause;
use doze_order::Distinct;
use doze_os::task::boxed;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinSet;

/// The wait before the first redial, doubled up to [`REDIAL_MAX`].
const REDIAL: Duration = Duration::from_secs(1);
/// The longest wait between looks while the engine does not run.
const REDIAL_MAX: Duration = Duration::from_secs(30);
/// And while it runs and does not answer: it may be back at any time.
const REDIAL_RUNS_MAX: Duration = Duration::from_secs(8);

/// Follows the engine for every container of `all` while the daemon runs, one added meanwhile too. The thread starts
/// with the first of them: a stack without one has none.
pub fn follow(engine: &doze_engine::Engine, all: &Containers) -> tokio::task::JoinHandle<()> {
    let (engine, all) = (engine.clone(), all.clone());
    doze_os::task::spawn(async move {
        all.any().await;
        let changes = all.changes();
        let Some(socket) = all.now().first().map(|p| p.socket.clone()) else {
            return;
        };
        // Before the thread looks at them all: what is added from here on is looked at here.
        let looked = socket.clone();
        let added = Added {
            looked_at: names(&all),
            changes,
            engine_runs: Box::new(move || doze_containers_client::daemon_runs(&looked)),
        };
        let (tx, rx) = unbounded_channel::<String>();
        let (told, heard) = (engine.clone(), all.clone());
        let watching = std::thread::Builder::new()
            .name("engine-truth".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                watch(&socket, &heard, &tx, |seen| {
                    hear_all(&told, &heard.now(), seen);
                });
            });
        if let Err(e) = watching {
            crate::say::say(format_args!("following the containers engine: {e}"));
            return;
        }
        settle_all(engine, all, rx, added).await;
    })
}

fn names(all: &Containers) -> BTreeSet<String> {
    let all = all.now();
    all.iter().map(|p| p.want.container.clone()).collect()
}

/// The containers added while the thread follows its connection, which has looked at the others already.
pub(super) struct Added {
    pub(super) looked_at: BTreeSet<String>,
    pub(super) changes: tokio::sync::watch::Receiver<Arc<Vec<Arc<ContainerPlanner>>>>,
    /// Whether there is an engine to ask: a look starts one where launchd holds its socket.
    pub(super) engine_runs: Box<dyn Fn() -> bool + Send>,
}

impl Added {
    /// Comes back once some are added: their names in the engine. Never when the list is gone.
    async fn next(&mut self) -> Vec<String> {
        loop {
            if self.changes.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
            let all = self.changes.borrow_and_update().clone();
            let now: BTreeSet<String> = all.iter().map(|p| p.want.container.clone()).distinct();
            let new: Vec<String> = now.difference(&self.looked_at).cloned().collect();
            self.looked_at = now;
            if !new.is_empty() {
                return new;
            }
        }
    }
}

/// Settles each container `rx` names, until nobody names one any more. They are looked at here, in turn, and brought
/// together each on a task of its own: an adoption lasts until its container is ready, and the others do not wait for it.
pub(super) async fn settle_all(
    engine: doze_engine::Engine,
    all: Containers,
    mut rx: UnboundedReceiver<String>,
    mut added: Added,
) {
    let mut bringing = Bringing::default();
    let (mut again, mut moved) = (Again::default(), engine.changes());
    again.moved(!unknown(&all).is_empty());
    loop {
        tokio::select! {
            first = rx.recv() => {
                let Some(first) = first else {
                    return;
                };
                // A burst of events is one look each.
                let mut due = BTreeSet::from([first]);
                while let Ok(n) = rx.try_recv() {
                    due.insert(n);
                }
                for p in due.iter().filter_map(|n| all.named(n)) {
                    hear(&engine, &p).await;
                    bringing.begin(&engine, &p);
                }
            }
            new = added.next() => {
                let new: Vec<_> = new.iter().filter_map(|n| all.named(n)).collect();
                look_at(&engine, &new, (added.engine_runs)(), &mut bringing).await;
            }
            // Whoever looked at one and did not learn what it is, it is looked at again from here.
            Ok(()) = moved.changed() => again.moved(!unknown(&all).is_empty()),
            () = again.comes() => {
                look_at(&engine, &unknown(&all), (added.engine_runs)(), &mut bringing).await;
                again.looked(!unknown(&all).is_empty());
            }
            Some(over) = bringing.tasks.join_next_with_id() => {
                let id = over.map_or_else(|e| e.id(), |(id, ())| id);
                bringing.end(&engine, id);
            }
        }
    }
}

/// Looks at each of `these` and has it brought together; with no engine running nobody is asked, which would start one.
async fn look_at(
    engine: &doze_engine::Engine,
    these: &[Arc<ContainerPlanner>],
    engine_runs: bool,
    bringing: &mut Bringing,
) {
    for p in these {
        if engine_runs {
            hear(engine, p).await;
            bringing.begin(engine, p);
        } else if p.heard(lost_seen(false)) {
            engine.nudge();
        }
    }
}

/// The containers being brought together with their instances: one task for each at a time.
#[derive(Default)]
pub(super) struct Bringing {
    pub(super) tasks: JoinSet<()>,
    /// By task: its container, and whether it was named again meanwhile.
    held: BTreeMap<tokio::task::Id, (Arc<ContainerPlanner>, bool)>,
}

impl Bringing {
    pub(super) fn begin(&mut self, engine: &doze_engine::Engine, p: &Arc<ContainerPlanner>) {
        if let Some((_, again)) = self.held.values_mut().find(|(q, _)| Arc::ptr_eq(p, q)) {
            *again = true;
            return;
        }
        let (e, q) = (engine.clone(), p.clone());
        let task = self
            .tasks
            .spawn(boxed(async move { bring(&e, &q, q.seen()).await }));
        self.held.insert(task.id(), (p.clone(), false));
    }

    /// Task `id` is over: once more, on what is heard by now, when its container was named meanwhile.
    pub(super) fn end(&mut self, engine: &doze_engine::Engine, id: tokio::task::Id) {
        if let Some((p, true)) = self.held.remove(&id) {
            self.begin(engine, &p);
        }
    }
}

/// Dials, follows, and dials again after a wait that grows while the engine does not run, until the task is gone.
/// `lost` is told what every container is while no connection follows them: asleep with no engine running, unknown
/// with one running.
fn watch(socket: &Path, all: &Containers, tx: &UnboundedSender<String>, lost: impl Fn(Seen)) {
    let mut wait = REDIAL;
    loop {
        if tx.is_closed() {
            return;
        }
        let runs = doze_containers_client::daemon_runs(socket);
        if runs && follow_once(socket, all, tx) {
            wait = REDIAL;
        }
        lost(lost_seen(
            runs && doze_containers_client::daemon_runs(socket),
        ));
        std::thread::sleep(wait);
        wait = (wait * 2).min(if runs { REDIAL_RUNS_MAX } else { REDIAL_MAX });
    }
}

/// What a container is while nothing follows it: asleep when the engine's daemon does not run (nothing of it runs),
/// unknown when it runs.
pub(super) const fn lost_seen(engine_runs: bool) -> Seen {
    if engine_runs {
        Seen::Unknown
    } else {
        Seen::Asleep
    }
}

/// Every container heard as `seen`; the stack's views look again when one moved.
fn hear_all(engine: &doze_engine::Engine, all: &[Arc<ContainerPlanner>], seen: Seen) {
    let mut moved = false;
    for p in all {
        moved |= p.heard(seen);
    }
    if moved {
        engine.nudge();
    }
}

/// One connection's life: every container looked at once, then each one an event names. `false`: it did not connect.
pub(super) fn follow_once(socket: &Path, all: &Containers, tx: &UnboundedSender<String>) -> bool {
    let Ok(mut c) = super::engine::connect(socket) else {
        return false;
    };
    for p in all.now().iter() {
        // One that ended while nothing was followed was not heard.
        p.use_ended();
    }
    for n in names(all) {
        if tx.send(n).is_err() {
            return true;
        }
    }
    let _ = c.events(None, |e| match e.kind {
        EventKind::Container(v) => match all.named(&v.name) {
            Some(p) => {
                p.use_ended();
                tx.send(v.name.clone()).is_ok()
            }
            None => !tx.is_closed(),
        },
        EventKind::ExecExited {
            container: Some(id),
            ..
        } => {
            let all = all.now();
            let its = all.iter().find(|p| p.id().as_ref() == Some(&id));
            its.inspect(|p| p.use_ended());
            !tx.is_closed()
        }
        _ => !tx.is_closed(),
    });
    true
}

/// How the engine is asked: with the patience of an act, or of a mere look.
type Asks = fn(&Path, &super::request::Want) -> Result<Option<ContainerView>, String>;

/// What the engine says of `p`'s container now, for whoever then does something to it. One that is another's (`namesake.rs`) is not there: nothing here
/// then puts it to sleep, stops it or takes it up.
async fn look(p: &ContainerPlanner) -> Result<Heard, String> {
    look_by(p, super::engine::found).await
}

async fn look_by(p: &ContainerPlanner, asks: Asks) -> Result<Heard, String> {
    let p = p.clone();
    doze_os::task::apart("look", move || {
        if p.is_another_folders() {
            return Ok(Seen::Gone.into());
        }
        let there = asks(&p.socket, &p.want)?;
        let its = there.filter(|v| p.want.container_elses(&v.request.labels).is_none());
        let heard = Heard::of_view(its.as_ref());
        let mut heard = p.decides().heard(heard, its.as_ref());
        if let Some(late) = &mut heard.late {
            late.why = super::ready_words::without_command(&late.why, &p.want);
        }
        if let Some(v) = its.filter(|_| heard.seen == Seen::Awake) {
            heard.main_shut = p.main_shut(&v);
            heard.shut = super::unopened_run::shut(&v, &p.want.beside);
        }
        Ok(heard)
    })
    .await?
}

/// Looks at one container afresh (an event only says when), and has the stack say what it is.
pub(super) async fn hear(engine: &doze_engine::Engine, p: &ContainerPlanner) {
    let seen = look_by(p, super::engine::glimpsed).await;
    if p.heard(seen.unwrap_or_default()) {
        engine.nudge();
    }
    super::unopened_run::begin(engine, p, super::unopened_run::GIVEN);
}

/// Before the stack decides anything about `block` (a verb, a connection at its front): its instance brought to
/// the engine's phase, as looked at now (`fresh`: a verb, worth one look) or as last heard (a connection: no
/// round trip). Nothing is done for a block that is no container, or while the phase is unknown.
pub async fn align(
    engine: &doze_engine::Engine,
    all: &[Arc<ContainerPlanner>],
    block: &str,
    fresh: bool,
) {
    let Some(p) = all.iter().find(|p| p.want.block == block) else {
        return;
    };
    if fresh && doze_containers_client::daemon_runs(&p.socket) {
        hear(engine, p).await;
    }
    bring(engine, p, p.seen()).await;
}

/// The instance of `p` brought to `seen` (`truth::reconcile`).
async fn bring(engine: &doze_engine::Engine, p: &ContainerPlanner, seen: Seen) {
    let block = &p.want.block;
    // Before anything is looked at: what is seen from here on is of this run, or of none.
    let run = engine.run_of(block);
    let Some(inst) = engine.get(block) else {
        return;
    };
    let fix = truth::reconcile(inst.state, inst.off, seen);
    if fix == Fix::Nothing {
        return;
    }
    if fix == Fix::SleepHere {
        return sleep_here(engine, p, run, inst.state).await;
    }
    crate::say::say(format_args!(
        "container {block}: the stack has it {}, the engine {seen:?}: {fix:?}",
        inst.state.as_str()
    ));
    if let Err(e) = apply(engine, p, fix).await {
        crate::say::say(format_args!("container {block}: {e}"));
    }
}

/// The container was last heard asleep and its instance runs: `run` is stopped, if that is still so. A phase takes a
/// moment to be heard, so the sleep may be of the run before (its container woke since), or the run may be on its way
/// out already (its own stop put the container to sleep). A connection comes in both, and acting on what was heard
/// stopped the very start that connection was waiting for. A run that is starting, or late and still setting itself up, is
/// up by the same look, and is left too.
async fn sleep_here(
    engine: &doze_engine::Engine,
    p: &ContainerPlanner,
    run: Option<u64>,
    state: doze_engine::State,
) {
    let block = &p.want.block;
    let Some(run) = run else {
        return;
    };
    // The stack is putting it to sleep itself, and stops it by the answer (`rest.rs`).
    engine.rested(block).await;
    let Ok(heard) = look(p).await else {
        return;
    };
    let now = heard.seen;
    if p.heard(heard) {
        engine.nudge();
    }
    if !matches!(now, Seen::Asleep | Seen::Halted) || engine.run_of(block) != Some(run) {
        return;
    }
    crate::say::say(format_args!(
        "container {block}: the stack has it {}, the engine {now:?}: {:?}",
        state.as_str(),
        Fix::SleepHere
    ));
    if let Err(e) = engine.stop_run(block, run, Cause::None).await {
        crate::say::say(format_args!("container {block}: {e}"));
    }
}

/// Does `fix`. An adoption that fails puts the container to sleep in the engine instead, but never one that is still
/// starting or is late: stopped while it sets itself up, a database would come up the next time with half its data.
pub(super) async fn apply(
    engine: &doze_engine::Engine,
    p: &ContainerPlanner,
    fix: Fix,
) -> Result<(), String> {
    let block = &p.want.block;
    let off = || engine.get(block).is_none_or(|i| i.off);
    match fix {
        // Only of the run that was looked at ([`sleep_here`]).
        Fix::Nothing | Fix::SleepHere => Ok(()),
        // Most often a connection to the port the engine publishes it on woke it.
        Fix::Adopt => match engine.wake(&p.want.block, Cause::Connection).await {
            Ok(_) => Ok(()),
            Err(e) => {
                let seen = look(p).await.unwrap_or_default().seen;
                if matches!(seen, Seen::Starting | Seen::Late | Seen::Unknown) {
                    return Err(format!("it is not ready ({e}); it is left to run"));
                }
                let idle = || !up(engine, block);
                p.end(idle, sleep_there).await?;
                Err(format!(
                    "the stack could not take it up ({e}); it was put to sleep in the engine"
                ))
            }
        },
        Fix::SleepThere => p.end(|| !up(engine, block), sleep_there).await,
        Fix::StopThere => p.end(off, stop_there).await,
    }
}

/// Whether the stack itself has `block` up, or is waking it.
fn up(engine: &doze_engine::Engine, block: &str) -> bool {
    let now = engine.get(block).map(|i| i.state);
    now.is_some_and(|s| s.running() || s == State::Booting)
}

fn sleep_there(p: &ContainerPlanner) -> Result<(), String> {
    // Something else woke it, perhaps a moment ago.
    let there = super::engine::found(&p.socket, &p.want).ok().flatten();
    let started = there.and_then(|v| v.started_ms);
    super::run::sleep_since(&p.socket, &p.want.container, started)
}

fn stop_there(p: &ContainerPlanner) -> Result<(), String> {
    super::engine::stop_if_up(&p.socket, &p.want.container)
}

/// Once the stack has done `asked` to `block`: the engine is looked at, told what it must still be (the container
/// asleep, or stopped), and looked at again. Why it is not, when it is not. With no engine running nothing of it
/// runs, and nothing is asked (a dial would start the engine). One a connection has woken since, through the stack, is
/// left awake: it slept, and somebody waits for it.
pub async fn after_verb(
    engine: &doze_engine::Engine,
    all: &[Arc<ContainerPlanner>],
    block: &str,
    asked: Asked,
) -> Result<(), String> {
    let Some(p) = all.iter().find(|p| p.want.block == block) else {
        return Ok(());
    };
    if !doze_containers_client::daemon_runs(&p.socket) {
        return Ok(());
    }
    let wanted = || match asked {
        Asked::Sleep => !up(engine, block),
        // One that is still being put to sleep counts as up, so that says nothing here.
        Asked::Off => engine.get(block).is_none_or(|i| i.off),
    };
    after_look(p, asked, &wanted).await
}

/// [`after_verb`] past its look at whether the engine runs (the tests' seam: the scripted engine holds no lock).
/// `wanted`: whether what was asked is still what the stack wants of it.
pub(super) async fn after_look(
    p: &ContainerPlanner,
    asked: Asked,
    wanted: &(dyn Fn() -> bool + Sync),
) -> Result<(), String> {
    let name = &p.want.container;
    let first = look(p).await?;
    let fix = truth::after(asked, first.seen);
    p.heard(first);
    if fix == Fix::Nothing || !wanted() {
        return Ok(());
    }
    let done = match fix {
        Fix::StopThere => p.end(wanted, stop_there).await,
        _ => p.end(wanted, sleep_there).await,
    };
    let last = look(p).await?;
    let seen = last.seen;
    p.heard(last);
    match (done, truth::after(asked, seen)) {
        (Ok(()), Fix::Nothing) => Ok(()),
        (Ok(()), _) if !wanted() => Ok(()),
        (Err(e), _) => Err(format!(
            "{name} is still {} in the containers engine: {e}",
            word(seen)
        )),
        (Ok(()), _) => Err(format!(
            "{name} is still {} in the containers engine after {}",
            word(seen),
            asked.doing()
        )),
    }
}

fn word(seen: Seen) -> &'static str {
    match seen {
        Seen::Starting | Seen::Awake | Seen::Late => "awake",
        Seen::Asleep => "asleep",
        Seen::Stopped | Seen::Halted | Seen::Gone => "stopped",
        Seen::Unknown => "unknown",
    }
}
