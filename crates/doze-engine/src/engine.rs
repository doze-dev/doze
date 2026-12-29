//! The engine handle: a stack at run time. Every decision is the [`Machine`]'s, made under one short lock that is never
//! held across an await; this shell runs what the machine says (tasks, processes, timers, files) and reports back.

use crate::error::{BuildError, Error};
use crate::events::{Cause, Event};
use crate::lifecycle::Now;
use crate::logs::RunLog;
use crate::machine::{Cancel, Effect, Machine};
use crate::process::Step;
use crate::stack::{Endpoint, Service, Stack};
use crate::state::{Holder, Instance};
use crate::steps::StepEnv;
use crate::supervise::Handle;
use doze_module_proto::msg::run::Ready;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

/// A running stack. Cheap to clone; every clone is the same engine.
#[derive(Debug, Clone)]
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
}

#[derive(Debug)]
pub(crate) struct Inner {
    /// Swapped whole when an instance is added or removed at run time; readers take the current one.
    stack: std::sync::RwLock<Arc<Stack>>,
    logs: doze_logstore::Store,
    journal: Option<doze_journal::Journal>,
    core: Mutex<Core>,
    changed: watch::Sender<u64>,
    transitions: broadcast::Sender<Instance>,
    events: broadcast::Sender<Event>,
    /// Every running instance's `watch`, looked at by one task (see [`crate::watch`]).
    watch_hub: Arc<crate::watch::Hub>,
    /// How many times the background loops (reaper, health prober) have woken: what the idle guard counts, so a timer
    /// that ticks with nothing to do is a failing test rather than a slow drain nobody sees.
    background_wakes: std::sync::atomic::AtomicU64,
    /// What the stack's host says about a failed start's cause (see [`crate::explain`]).
    pub(crate) explain: crate::explain::Hook,
    /// What the stack's host says of who is at an address (see [`crate::taken`]).
    pub(crate) taken: crate::taken::Hook,
    /// What the stack's host says may not start (see [`crate::bar`]).
    pub(crate) bar: crate::bar::Hook,
    pub(crate) renewed: crate::tasks::run::Renewed,
}

/// The machine and the I/O resources it refers to, behind one lock.
#[derive(Debug)]
pub(crate) struct Core {
    pub(crate) m: Machine,
    /// Running units by generation.
    pub(crate) handles: BTreeMap<u64, Handle>,
    /// Starts in flight by id.
    pub(crate) boots: BTreeMap<u64, watch::Receiver<Phase>>,
    /// What cancels each start in flight.
    pub(crate) cancels: BTreeMap<u64, watch::Sender<Option<Cancel>>>,
    pub(crate) live: BTreeMap<String, Live>,
}

/// What the shell keeps for one instance's latest start.
#[derive(Debug, Default)]
pub(crate) struct Live {
    pub(crate) endpoint: Endpoint,
    pub(crate) log: Option<RunLog>,
    /// `on_ready` and `stop` steps with where they run.
    pub(crate) steps: Option<(Vec<Step>, Vec<Step>, StepEnv)>,
    /// A long-lived process the engine watches (the health prober looks at these).
    pub(crate) supervised: bool,
    /// Its readiness check, which the health prober repeats.
    pub(crate) health: Option<Ready>,
    /// Its `watch` files, and what a save of them has to do.
    pub(crate) saves: crate::saved::Saves,
    /// The CPU time it had used when its idle time began.
    pub(crate) reading: Option<crate::work::Reading>,
    /// Why its last stop ended in a kill, when it did.
    pub(crate) killed: Option<String>,
    /// What its start is at.
    pub(crate) doing: Option<crate::doing::Doing>,
    /// The step of its start that runs.
    pub(crate) cut: Arc<crate::cut_short::CutShort>,
}

/// Where a start stands.
#[derive(Debug, Clone)]
pub(crate) enum Phase {
    Booting,
    Ready(Endpoint),
    Failed(Error),
}

/// Builds an [`Engine`] from a stack made in code (doze-config fills the same [`Stack`] from doze.hcl).
#[derive(Debug)]
pub struct Builder {
    stack: Stack,
}

impl Builder {
    /// The stack's idle time.
    pub fn idle_timeout(mut self, d: Duration) -> Builder {
        self.stack.idle_timeout = Some(d);
        self
    }

    /// The file errors name (`doze.hcl` unless set).
    pub fn config_name(mut self, name: &str) -> Builder {
        self.stack.config_name = name.into();
        self
    }

    /// doze's own variables for every process, step, hook and probe it runs (see [`crate::process::with_extra`]).
    pub fn extra_env(mut self, env: BTreeMap<String, String>) -> Builder {
        self.stack.extra_env = env;
        self
    }

    /// What the log store keeps per instance.
    pub fn log_limits(mut self, limits: doze_logstore::Options) -> Builder {
        self.stack.log_limits = limits;
        self
    }

    /// The doze home it is in (`data_dir` unless set).
    pub fn home(mut self, dir: impl Into<PathBuf>) -> Builder {
        self.stack.home = dir.into();
        self
    }

    /// Where the applied state (task records) is kept (`<data_dir>/.doze/state.json` unless set).
    pub fn state_file(mut self, path: impl Into<PathBuf>) -> Builder {
        self.stack.state_file = path.into();
        self
    }

    /// Adds a service.
    pub fn service(mut self, s: Service) -> Builder {
        let node = crate::tasks::Node::of(&s);
        self.stack.nodes.insert(s.name.clone(), node);
        self.stack.services.push(s);
        self
    }

    /// Checks the stack and builds the engine. Call within a tokio runtime.
    pub fn build(self) -> Result<Engine, BuildError> {
        Engine::new(self.stack)
    }
}

impl Engine {
    /// A builder for stack `name`, keeping its state under `data_dir` (`<home>/projects/<slug>`).
    pub fn builder(name: &str, data_dir: impl Into<PathBuf>) -> Builder {
        let data_dir: PathBuf = data_dir.into();
        let stack = Stack {
            name: name.into(),
            config_name: "doze.hcl".into(),
            state_file: data_dir.join(".doze").join("state.json"),
            home: data_dir.clone(),
            data_dir,
            idle_timeout: None,
            services: Vec::new(),
            nodes: BTreeMap::new(),
            extra_env: BTreeMap::new(),
            log_limits: doze_logstore::Options::default(),
        };
        Builder { stack }
    }

    /// The engine for a whole stack.
    pub fn new(stack: Stack) -> Result<Engine, BuildError> {
        crate::graph::check(&stack)?;
        let names = stack.run_here().map(|s| s.name.clone());
        let mut m = Machine::new(names, &stack.config_name, stack.idle_timeout);
        for s in &stack.services {
            if matches!(s.kind, crate::stack::Kind::Task(_)) {
                m.declare_task(&s.name);
            }
            m.rests(&s.name, crate::process::declared_policy(s));
        }
        // The channel starts at the table's version, so the first update after a subscribe is not a change.
        let version = m.table().version();
        let core = Core {
            m,
            handles: BTreeMap::new(),
            boots: BTreeMap::new(),
            cancels: BTreeMap::new(),
            live: BTreeMap::new(),
        };
        let logs = doze_logstore::Store::with_options(stack.logs_dir(), stack.log_limits);
        // The record screens read. Without it the engine still runs (Go's daemon: "nothing will be recorded").
        let journal = match doze_journal::Journal::open(&stack.journal_path(), 0) {
            Ok(j) => Some(j),
            Err(err) => {
                tracing::warn!("journal: {err} (nothing will be recorded)");
                None
            }
        };
        let inner = Inner {
            logs,
            journal,
            stack: std::sync::RwLock::new(Arc::new(stack)),
            core: Mutex::new(core),
            changed: watch::channel(version).0,
            transitions: broadcast::channel(256).0,
            events: broadcast::channel(1024).0,
            watch_hub: crate::watch::Hub::new(),
            background_wakes: std::sync::atomic::AtomicU64::new(0),
            explain: crate::explain::Hook::default(),
            taken: crate::taken::Hook::default(),
            bar: crate::bar::Hook::default(),
            renewed: crate::tasks::run::Renewed::default(),
        };
        Ok(Engine {
            inner: Arc::new(inner),
        })
    }

    /// The stack it runs.
    pub fn stack(&self) -> Arc<Stack> {
        self.inner
            .stack
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// What every instance printed: runs kept on disk, readable while it runs and after.
    pub fn logs(&self) -> &doze_logstore::Store {
        &self.inner.logs
    }

    /// The journal the engine writes (`None` if it could not be opened); the `journal` topic subscribes to it.
    pub fn journal(&self) -> Option<&doze_journal::Journal> {
        self.inner.journal.as_ref()
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        self.inner
            .core
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `f` on the state, then publishes what changed.
    pub(crate) fn update<R>(&self, f: impl FnOnce(&mut Core) -> R) -> R {
        let now = Now::current();
        let (r, moved, version) = {
            let mut core = self.lock();
            let r = f(&mut core);
            let t = core.m.table_mut();
            (r, t.take_transitions(now), t.version())
        };
        for inst in moved {
            let _ = self.inner.transitions.send(inst);
        }
        self.inner.changed.send_if_modified(|v| {
            let moved = *v != version;
            *v = version;
            moved
        });
        r
    }

    /// Runs the machine's effects; the tasks it started that a caller may wait for (stops).
    pub(crate) fn run(&self, fx: Vec<Effect>) -> Vec<JoinHandle<()>> {
        let mut waits = Vec::new();
        for f in fx {
            match f {
                Effect::Journal(e) => self.event(e),
                Effect::WritePids { name, pids } => self.pids(&name).write(&pids),
                Effect::RemovePids { name } => self.pids(&name).remove(),
                Effect::StopUnit { name, generation } => {
                    waits.push(crate::stop::spawn_stop(self, name, generation))
                }
                Effect::Schedule { name, timer, delay } => {
                    crate::stop::spawn_timer(self, name, timer, delay)
                }
                Effect::RestartNow { name } => {
                    let e = self.clone();
                    doze_os::task::spawn(async move {
                        if let Err(err) = e.wake(&name, Cause::Restart).await {
                            tracing::warn!("restart of \"{name}\" failed: {err}");
                        }
                    });
                }
                // Starts are spawned by the wake that decided them (it knows how far to wake).
                Effect::StartBoot { .. } => {}
                Effect::CancelBoot { boot, why, .. } => waits.push(self.cancel_boot(boot, why)),
            }
        }
        waits
    }

    /// Where `name`'s processes are recorded.
    pub(crate) fn pids(&self, name: &str) -> crate::pidfile::Pids {
        crate::pidfile::Pids::new(&self.stack().run_dir(), name)
    }

    /// Cancels start `boot`; the task ends once the start has dropped what it was doing.
    fn cancel_boot(&self, boot: u64, why: Cancel) -> JoinHandle<()> {
        let rx = {
            let c = self.lock();
            if let Some(tx) = c.cancels.get(&boot) {
                let _ = tx.send(Some(why));
            }
            c.boots.get(&boot).cloned()
        };
        doze_os::task::spawn(async move {
            if let Some(mut rx) = rx {
                let _ = rx.wait_for(|p| !matches!(p, Phase::Booting)).await;
            }
        })
    }

    /// Records what was done to an instance, by the engine or by whoever runs something in it: into the journal, then to
    /// subscribers of [`Engine::events`].
    pub fn event(&self, mut e: Event) {
        if !e.detail.is_empty() {
            e.detail = self.shown(&e.instance).text(e.detail);
        }
        tracing::debug!(kind = e.kind.as_str(), instance = %e.instance, detail = %e.detail);
        if let Some(j) = &self.inner.journal {
            j.append(e.to_journal());
        }
        let _ = self.inner.events.send(e);
    }

    /// How what is said of `name` is shown.
    pub(crate) fn shown(&self, name: &str) -> crate::stack::Shown {
        let stack = self.stack();
        stack
            .service(name)
            .map(|s| s.shown.clone())
            .unwrap_or_default()
    }

    pub(crate) fn service(&self, name: &str) -> Result<Service, Error> {
        let stack = self.stack();
        let config = stack.config_name.clone();
        stack.service(name).cloned().ok_or(Error::NotDeclared {
            name: name.into(),
            config,
        })
    }

    /// Every instance, sorted by name.
    pub fn snapshot(&self) -> Vec<Instance> {
        self.lock().m.table().snapshot(Now::current())
    }

    /// One instance.
    pub fn get(&self, name: &str) -> Option<Instance> {
        self.lock().m.table().get(name, Now::current())
    }

    /// How many times `name` was ready after a start: when that is another number than before, it ran meanwhile.
    pub fn times_ready(&self, name: &str) -> u64 {
        self.lock().m.table().times_ready(name)
    }

    /// Transitions as they happen (lossy: a slow reader misses some and should take a fresh [`Engine::snapshot`]).
    pub fn transitions(&self) -> broadcast::Receiver<Instance> {
        self.inner.transitions.subscribe()
    }

    /// How many times the background loops have woken (see [`Engine::background`]).
    pub fn background_wakes(&self) -> u64 {
        self.inner
            .background_wakes
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn background_woke(&self) {
        self.inner
            .background_wakes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// What watches the files of this engine's instances.
    pub(crate) fn watch_hub(&self) -> &Arc<crate::watch::Hub> {
        &self.inner.watch_hub
    }

    /// A version that moves on every change, connection churn included.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.inner.changed.subscribe()
    }

    /// Says that something the engine does not keep, but a view of it shows, moved (a stack container's phase in the
    /// containers engine): every follower of [`Engine::changes`] looks again.
    pub fn nudge(&self) {
        self.inner.changed.send_modify(|_| {});
    }

    /// What the engine does, as journal events.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    /// Why `name` is awake: the running services that need it, a pin, client connections. Empty when it is not running.
    pub fn holders(&self, name: &str) -> Vec<Holder> {
        self.lock().m.holders(name, Now::current())
    }

    /// One more client connection to `name` (the proxy calls this once a wake returned).
    pub fn acquire(&self, name: &str) {
        self.update(|c| c.m.acquire(name));
    }

    /// One client connection fewer.
    pub fn release(&self, name: &str) {
        self.update(|c| c.m.release(name, Now::current()));
    }

    /// One more client connection to `name`, given back when the [`Hold`] drops; `None` when `name` is not declared.
    /// Unlike [`Engine::release`] by name, a hold that outlives a remove and an add of the same name gives back
    /// nothing of the new instance's.
    pub fn hold(&self, name: &str) -> Option<Hold> {
        let generation = self.update(|c| c.m.acquire_held(name))?;
        Some(Hold {
            engine: self.clone(),
            name: name.to_owned(),
            generation,
        })
    }

    /// Flips the pin; returns the new value.
    pub fn toggle_pin(&self, name: &str) -> Result<bool, Error> {
        self.ours(name)?;
        let (on, fx) = self.update(|c| c.m.toggle_pin(name))?;
        self.run(vec![fx]);
        Ok(on)
    }

    /// `name` cannot be reached at all, for `why` (a listener of its could not be opened; the message names the
    /// address): it shows failed with `why`, and every start of it (or of what needs it) fails with `why`, until
    /// [`Engine::set_reachable`].
    pub fn set_unreachable(&self, name: &str, why: &str) -> Result<(), Error> {
        let fx = self.update(|c| c.m.set_unreachable(name, why))?;
        self.run(fx);
        Ok(())
    }

    /// Why `name` cannot be reached, if it cannot ([`Engine::set_unreachable`]).
    pub fn unreachable(&self, name: &str) -> Option<String> {
        self.update(|c| c.m.unreachable(name))
    }

    /// `name`'s listener is open after all: it is asleep, and starts as any other.
    pub fn set_reachable(&self, name: &str) {
        self.update(|c| c.m.set_reachable(name));
    }

    /// Why the last stop of `name` ended in a kill, in words; `None`: it stopped by itself, or this engine never stopped it.
    pub fn killed_at_stop(&self, name: &str) -> Option<String> {
        self.update(|c| c.live.get(name).and_then(|l| l.killed.clone()))
    }

    /// Takes `name` out of this run (stops it; every start is refused) or puts it back (nothing starts at once). Off, it
    /// comes back once nothing of it is left, also of what was being stopped already: who asks may be about to work on its
    /// data.
    pub async fn set_off(&self, name: &str, off: bool) -> Result<(), Error> {
        self.ours(name)?;
        let fx = self.update(|c| {
            if let Some(l) = c.live.get_mut(name).filter(|_| off) {
                l.saves.end();
            }
            c.m.set_off(name, off)
        })?;
        for w in self.run(fx) {
            let _ = w.await;
        }
        if off {
            self.ended(name).await;
        }
        Ok(())
    }
}

#[path = "engine_live.rs"]
mod live;
#[path = "engine_wake.rs"]
mod wake;

/// A client connection counted against one declaration of an instance (see [`Engine::hold`]).
#[derive(Debug)]
pub struct Hold {
    engine: Engine,
    name: String,
    generation: u64,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let (name, generation) = (&self.name, self.generation);
        self.engine
            .update(|c| c.m.release_held(name, generation, Now::current()));
    }
}
