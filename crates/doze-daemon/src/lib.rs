//! The doze daemon (Go's `internal/daemon` and `internal/control/server.go`): one stack's [`doze_engine::Engine`]
//! served over control protocol 2 on a local socket, so the CLI and the desktop app drive it as they drove Go's.
//!
//! The wire is doze-control's (NDJSON, the hello, ids, `cancel`, the frames); this crate is the server side: the
//! connection loop ((`session`)), the unary ops ((`unary`)), the streams and topics ((`topics`)), the instance
//! view the wire carries ([`view`]), `doze __daemon` itself ([`entry`]) and its lifecycle from outside ([`ctl`]). What the engine does not know about an instance (its engine name, version, kind,
//! endpoint words) comes from the config as [`Labels`]; the daemon never reads doze.hcl itself.
//!
//! The control channel runs on the daemon's runtime, not on threads of its own: the accept loop, each connection, and
//! each request and stream are tasks, so the daemon's thread count does not grow with its clients ([`Limits`] caps
//! what one client can start). Work that blocks (removing a data folder, reading a log or the journal from disk) goes
//! to the runtime's blocking threads. A unary request runs to its end even if its client goes (Go ran them on the
//! daemon's context); a stream ends with its connection or its `cancel`.

pub mod address;
mod admin;
pub mod after_stop;
mod answers;
pub mod asleep;
mod blocks;
mod ca_env;
pub mod came_back;
pub mod catalog;
mod client;
mod console;
pub mod container;
pub mod ctl;
mod data;
#[cfg(all(test, unix))]
mod data_while_stopping_tests;
pub mod door;
pub mod downloads;
pub mod entry;
pub mod front;
mod front_udp;
pub mod gate;
mod held;
mod hold;
mod judge;
pub mod left_running;
pub mod lint;
mod listens;
pub mod live;
mod meters;
pub mod moved_ports;
pub mod names;
pub mod not_loaded;
pub mod not_ours;
mod not_stopped;
pub mod notices;
mod outbox;
mod own_url;
pub mod places;
pub mod planners;
mod ports_beside;
pub mod reopen;
mod reread;
mod reset_note;
pub mod reset_plan;
mod resets_owed;
mod restores;
mod say;
mod session;
mod settle;
pub mod share;
pub mod shares;
pub mod spec_tree;
pub mod started_pins;
pub mod state_folder;
pub mod stopping;
pub mod tls;
mod topics;
mod unary;
pub mod view;
mod wipe;
mod wire;
mod work;
mod worktree;
pub mod zone_peer;

pub use view::Labels;

use doze_engine::Engine;
use doze_engine::graph::Holds;
use doze_os::local_async::Listener;
pub use entry::DaemonLock;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

/// Where a stack's daemon listens (Go's `ControlSocketPath`): `<data_dir>/run/doze.admin.sock`.
/// Stops the engines and apps that a daemon which was killed left running for the stack whose data folder is
/// `data_dir`, each asked to stop and given its grace before any kill; `None` when there were none, else what was done
/// in one sentence. For `doze down` with no daemon. A running daemon's own processes match their records too, so
/// the sweep runs only while this holds the lock a daemon holds for its whole life (`doze.daemon.lock`): with a
/// daemon running or starting it sweeps nothing. It blocks while they stop, and tells `say` what it waits for.
///
/// # Errors
/// A daemon holds the lock, or the lock could not be taken: nothing was swept.
pub fn stop_leftovers(
    data_dir: &Path,
    say: &mut dyn FnMut(String),
) -> Result<Option<String>, String> {
    let held = hold_to_stop(data_dir)?;
    let said = swept(data_dir, say);
    drop(held);
    Ok(said)
}

/// The daemon lock, taken by who stops what a daemon left.
fn hold_to_stop(data_dir: &Path) -> Result<DaemonLock, String> {
    // The project it was last for stays on the record: a list of what is left behind asks for it.
    let served = state_folder::serves_line(state_folder::said_to_serve(data_dir).as_deref());
    let held = entry::daemon_lock(&ctl::RunDir::of(data_dir))?;
    // Not a daemon: whoever looks at the lock meanwhile must not take the pid file's process for its holder.
    entry::write_holder(&held, &format!("down{served}"))
        .map_err(|e| format!("writing the daemon lock: {e}"))?;
    Ok(held)
}

/// The sweep, under the lock its caller holds: all at once, for doze.hcl, which says the order, may be gone with its project.
fn swept(data_dir: &Path, say: &mut dyn FnMut(String)) -> Option<String> {
    let swept =
        doze_engine::leftovers::sweep(ctl::RunDir::of(data_dir).path(), &Holds::default(), say);
    (!swept.is_empty()).then(|| entry::leftovers_said(&swept))
}

/// Who holds the daemon lock of the stack whose data folder is `data_dir` (`doze.daemon.lock`, held from a
/// daemon's first moments to its last).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockHolder {
    /// Nobody: no daemon runs or is starting, whatever a pid file says.
    Nobody,
    /// The daemon with this pid, as it wrote in the lock when it took it, with the mark of that very process
    /// (`doze_os::identity::mark`; `None` where it could not read its own). A pid alone proves little: the lock
    /// file outlives a daemon that was killed, and the number goes to another process. The mark does not.
    Named { pid: u32, mark: Option<String> },
    /// Somebody who did not say (a daemon of an older doze, or one in its first moment), or, on Windows, anybody: a
    /// file locked there cannot be read by another process, so what its holder wrote is not to be had.
    Unnamed,
    /// The lock could not be looked at, or its holder is not a daemon (a `doze down` stopping what one left).
    Unknown,
}

/// Who holds the daemon lock now. The look takes the lock shared, which only a holder (who has it exclusively)
/// refuses: two looks at once never see each other as a holder, and what the file says is read only when somebody
/// really holds it.
#[must_use]
pub fn lock_holder(data_dir: &Path) -> LockHolder {
    look(data_dir).err().unwrap_or(LockHolder::Nobody)
}

/// The daemon lock held shared, so no daemon starts until it is dropped; `None` inside: none ever ran here, and there is
/// no lock. A daemon that starts waits a moment for it, and no longer.
///
/// # Errors
/// Who holds it.
pub(crate) fn look(data_dir: &Path) -> Result<Option<std::fs::File>, LockHolder> {
    let file = ctl::RunDir::of(data_dir).path().join("doze.daemon.lock");
    let lock = match doze_os::fs::open_lock_to_look(&file) {
        Ok(lock) => lock,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(LockHolder::Unknown),
    };
    match lock.try_lock_shared() {
        Ok(()) => Ok(Some(lock)),
        Err(std::fs::TryLockError::Error(_)) => Err(LockHolder::Unknown),
        Err(std::fs::TryLockError::WouldBlock) => Err(match std::fs::read_to_string(&file) {
            Ok(said) => holder_said(&said),
            Err(_) if cfg!(windows) => LockHolder::Unnamed,
            Err(_) => LockHolder::Unknown,
        }),
    }
}

/// Whether who holds the daemon lock is a `doze down` that stops what a daemon left ([`hold_to_stop`]).
fn held_by_down(data_dir: &Path) -> bool {
    let file = ctl::RunDir::of(data_dir).path().join("doze.daemon.lock");
    let said = std::fs::read_to_string(file).unwrap_or_default();
    said.split_whitespace().next() == Some("down")
}

/// What a holder wrote of itself in the first line of the lock: `<pid> <mark>`, `<pid>`, or nothing.
fn holder_said(said: &str) -> LockHolder {
    // The line after it is the project's (`state_folder::serves`).
    let mut words = said.lines().next().unwrap_or_default().split_whitespace();
    let Some(first) = words.next() else {
        return LockHolder::Unnamed;
    };
    match first.parse::<u32>() {
        Ok(pid) if pid != 0 => LockHolder::Named {
            pid,
            mark: words.next().map(str::to_owned),
        },
        _ => LockHolder::Unknown,
    }
}

/// The daemon lock of the stack whose data folder is `data_dir`, taken: no daemon starts for it until this is dropped
/// (`doze uninstall`, while the folder goes).
///
/// # Errors
/// A daemon holds it, or it could not be taken.
pub fn hold(data_dir: &Path) -> Result<DaemonLock, String> {
    let held = entry::daemon_lock(&ctl::RunDir::of(data_dir))?;
    // Not a daemon: whoever looks meanwhile must not take the pid file's process for its holder.
    entry::write_holder(&held, "uninstall").map_err(|e| e.to_string())?;
    Ok(held)
}

/// The pids [`stop_leftovers`] would ask to stop now. It signals nothing.
#[must_use]
pub fn leftovers_now(data_dir: &Path) -> Vec<u32> {
    let left = doze_engine::leftovers::would_stop(ctl::RunDir::of(data_dir).path());
    left.into_iter().map(|(_, pid)| pid).collect()
}

pub fn socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join("run").join("doze.admin.sock")
}

/// How much the control socket takes on: Go's daemon had no caps, so a client that opened connections in a loop, or
/// requests on one, could grow it without end. A client that stops reading is not cut off (`doze logs -f | less`,
/// paused): what it holds is bounded by these and the connection's queue.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Open connections. The app holds one or two, each CLI command one while it runs; 128 leaves room for scripts
    /// running `doze` in parallel. Past it a connection is answered with an error in place of the hello and closed.
    pub connections: usize,
    /// Requests and streams one connection runs at once. The app runs a few streams and a handful of requests; the CLI
    /// one at a time. Past it a request is answered with an error at once (a stream as a refused one). A request that
    /// outlives its client (a unary one runs to its end) keeps its place, and its connection's slot, until it ends.
    pub in_flight: usize,
    /// Requests and streams the daemon runs at once over all connections, those whose clients have gone included:
    /// connecting, starting long requests and leaving, over and over, cannot pile up work without end. Past it a
    /// request is answered with an error at once.
    pub all_in_flight: usize,
    /// How long a new connection has to send its hello before it is closed: silent sockets would otherwise hold
    /// connection slots for ever. doze-control's client waits as long for the answer ([`doze_control::HELLO_TIMEOUT`]).
    pub hello: Duration,
    /// Bytes waiting for one client before the tasks writing to it wait: a client that stops reading holds at most
    /// this much of the daemon's memory, however large its answers (a 10,000-line log tail). A frame larger than this
    /// takes all of it.
    pub outbox_bytes: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            connections: 128,
            in_flight: 64,
            all_in_flight: 512,
            hello: doze_control::HELLO_TIMEOUT,
            outbox_bytes: 8 << 20,
        }
    }
}

/// Connections being turned away at once (each told why for up to about half a second). Past it a connection over the
/// cap is closed without a word: each one being told holds two descriptors.
const TURNING_AWAY: usize = 16;

/// Long blocking jobs at once (see `Inner::heavy`); the runtime has four blocking threads.
const HEAVY: usize = 2;

/// What the status op says about the stack as a whole (Go's `Response` fields of `Status`).
#[derive(Debug, Clone, Default)]
pub struct StackInfo {
    /// The proxy's address (`listen`), empty without one.
    pub listen: String,
    /// The folder doze.hcl is in.
    pub dir: String,
    /// When the config was loaded.
    pub loaded: Option<std::time::SystemTime>,
    /// The doze this daemon runs, said in every hello.
    pub build: doze_control::Build,
    /// The config's `output` blocks as it evaluated them (what the `outputs` op answers), in declared order.
    pub outputs: Vec<doze_control::OutputView>,
}

/// What a second read of doze.hcl without a restart brought (the `reread` module).
#[derive(Debug)]
pub(crate) struct Reread {
    /// When the file was read.
    pub(crate) at: std::time::SystemTime,
    /// Its `output` blocks, in place of [`StackInfo::outputs`].
    pub(crate) outputs: Vec<doze_control::OutputView>,
}

/// One stack's daemon: the engine, what the config says about each instance, and the socket.
#[derive(Debug, Clone)]
pub struct Daemon {
    pub(crate) inner: Arc<Inner>,
    /// What its control socket takes on: the daemon's own, not its shared state's, so [`Daemon::with_limits`] works
    /// on any copy (the server takes the limits of the copy [`Daemon::serve`] is called on).
    pub(crate) limits: Limits,
}

#[derive(Debug)]
pub(crate) struct Inner {
    pub(crate) engine: Engine,
    /// What the config says of each instance (instances added or removed at run time change it).
    pub(crate) labels: RwLock<BTreeMap<String, Labels>>,
    pub(crate) info: StackInfo,
    /// The last time doze.hcl was read again since `info`; `None` when it has not been.
    pub(crate) reread: RwLock<Option<Reread>>,
    pub(crate) rt: tokio::runtime::Handle,
    pub(crate) socket: PathBuf,
    pub(crate) stopping: AtomicBool,
    /// Told true as the daemon of the shared containers ends: every connection is then answered and closed. Each has a
    /// receiver until that is done.
    pub(crate) leaves: tokio::sync::watch::Sender<bool>,
    /// Connections open now.
    pub(crate) open: Arc<AtomicUsize>,
    /// Long blocking jobs a request can start (reading doze.hcl again, lint): two at a time, so
    /// they never hold all of the runtime's blocking threads that log follows and journal reads need.
    pub(crate) heavy: Arc<tokio::sync::Semaphore>,
    /// A test that has this keeps every reset before its wipe.
    #[cfg(test)]
    pub(crate) wipes: Arc<tokio::sync::Mutex<()>>,
    /// Recent meter readings.
    pub(crate) meters: meters::Ring,
    /// What the stack's containers use, as the containers engine last said.
    pub(crate) usage: Arc<container::usage::Meters>,
    /// Each module instance, for its data, console and client.
    pub(crate) modules: entry::Modules,
    /// What adds an instance at run time (`None`: this daemon cannot).
    pub(crate) live: Option<live::Live>,
    /// Instances an add, change, reset or remove is changing now: one at a time per name.
    pub(crate) works: work::Works,
    /// What is held still for who copies its data.
    pub(crate) holds: hold::Holds,
    /// The instances a reset of this run left half done, each with whether it was turned off before.
    pub(crate) before_reset: Mutex<BTreeMap<String, bool>>,
    /// The stack's container blocks, whose sleep and off are checked in the engine afterwards.
    pub(crate) containers: container::Containers,
    /// The shared containers this stack uses, by block.
    pub(crate) uses: share::Uses,
    /// What of this stack was stopped for want of one, until it is back.
    pub(crate) waiting: Arc<share::Waiting>,
    /// What is known of the containers that projects share, in the daemon that runs them (`share`); `None` in any other.
    pub(crate) shares: Option<share::Shares>,
    /// How that daemon adds and changes them.
    pub(crate) host: Option<share::Host>,
    /// Who is inside: connections and the work of requests (`door`).
    pub(crate) door: door::Door,
    /// Who holds the port each failed start could not have, beside the words it wrote (`held`): views' `held_by`.
    pub(crate) held: Arc<held::Said>,
    /// What it keeps for the daemon that brings the project back after a restart; `None` in a test's.
    pub(crate) kept: Option<Arc<came_back::Kept>>,
}

/// A running server; dropping it does not stop it, [`Serving::stop`] does.
#[derive(Debug)]
pub struct Serving {
    daemon: Daemon,
    accept: Mutex<Option<tokio::task::JoinHandle<()>>>,
    stop: tokio::sync::watch::Sender<bool>,
}

impl Daemon {
    /// A daemon for `engine`, listening at [`socket_path`] of its stack's data folder. Call within a tokio runtime.
    pub fn new(engine: Engine, labels: BTreeMap<String, Labels>, info: StackInfo) -> Daemon {
        let socket = socket_path(&engine.stack().data_dir);
        Daemon::at(engine, labels, info, socket)
    }

    /// The same, at another socket path (tests, a temporary home).
    pub fn at(
        engine: Engine,
        labels: BTreeMap<String, Labels>,
        info: StackInfo,
        socket: PathBuf,
    ) -> Daemon {
        engine.bar_starts_with(Arc::new(|stack, name| {
            // A container's planner asks for its own.
            reset_note::Place::of(stack).barred(name, None)
        }));
        let inner = Inner {
            engine,
            labels: RwLock::new(labels),
            info,
            reread: RwLock::default(),
            rt: tokio::runtime::Handle::current(),
            socket,
            stopping: AtomicBool::new(false),
            leaves: tokio::sync::watch::Sender::new(false),
            open: Arc::default(),
            heavy: Arc::new(tokio::sync::Semaphore::new(HEAVY)),
            #[cfg(test)]
            wipes: Arc::default(),
            meters: meters::Ring::default(),
            usage: Arc::default(),
            modules: entry::Modules::default(),
            live: None,
            works: work::Works::default(),
            holds: hold::Holds::default(),
            before_reset: Mutex::default(),
            containers: container::Containers::default(),
            uses: share::Uses::default(),
            waiting: Arc::default(),
            shares: None,
            host: None,
            door: door::Door::default(),
            held: Arc::default(),
            kept: None,
        };
        Daemon {
            inner: Arc::new(inner),
            limits: Limits::default(),
        }
    }

    /// The module instances it serves data and consoles for. Before [`Daemon::serve`] and before it is cloned.
    #[must_use]
    pub fn with_modules(mut self, modules: entry::Modules) -> Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.modules = modules;
        }
        self
    }

    /// How much its control socket takes on: the server [`Daemon::serve`] starts on this copy uses these.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Daemon {
        self.limits = limits;
        self
    }

    /// What adds shared containers at run time, and reads doze.hcl again (the `reread` op). Before [`Daemon::serve`] and
    /// before it is cloned.
    #[must_use]
    pub fn with_live(mut self, live: live::Live) -> Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.door = live.front().door().clone();
            inner.live = Some(live);
        }
        self
    }

    /// The shared containers this stack uses. Before [`Daemon::serve`] and before it is cloned.
    #[must_use]
    pub(crate) fn with_uses(mut self, uses: share::Uses) -> Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.uses = uses;
        }
        self
    }

    /// What it keeps for the one after a restart. Before [`Daemon::serve`] and before it is cloned.
    #[must_use]
    pub(crate) fn with_kept(mut self, kept: Arc<came_back::Kept>) -> Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.kept = Some(kept);
        }
        self
    }

    /// Has `front` ask this daemon what a connection needs: a module's other listeners, and a module that takes its
    /// clients itself (handed them with `tls`, the stack's client TLS).
    pub fn answer_front(&self, front: &front::Front, tls: Option<tls::WireTls>) {
        front.set_targets(std::sync::Arc::new(wire::Targets::new(self, tls)));
    }

    /// [`Daemon::answer_front`], and a failed start of `stack`'s, whose doze.hcl is in `folder`, then says who holds the port it could not have
    /// (the `held` module).
    pub fn answer_front_of(
        &self,
        front: &Arc<front::Front>,
        tls: Option<tls::WireTls>,
        stack: String,
        folder: std::path::PathBuf,
    ) {
        self.answer_front(front, tls);
        let whose = (stack, folder);
        held::explain(self.engine(), front.clone(), whose, self.inner.held.clone());
        not_ours::tell(self);
    }

    /// What the config says of `name`.
    pub(crate) fn label(&self, name: &str) -> Option<Labels> {
        read(&self.inner.labels).get(name).cloned()
    }

    /// Every instance's labels, as they are now.
    pub(crate) fn labels(&self) -> BTreeMap<String, Labels> {
        read(&self.inner.labels).clone()
    }

    /// Module instance `name`, if it is one.
    pub(crate) fn module(&self, name: &str) -> Option<Arc<doze_engine::modules::ModuleInstance>> {
        self.inner.modules.get(name).cloned()
    }

    /// Every module instance it has now.
    pub(crate) fn modules(&self) -> Vec<Arc<doze_engine::modules::ModuleInstance>> {
        self.inner.modules.values().cloned().collect()
    }

    /// The engine it serves.
    pub fn engine(&self) -> &Engine {
        &self.inner.engine
    }

    /// Keeps recent meter readings while nobody subscribes to them (Go's `runMeters`), until aborted.
    pub fn keep_meters(&self) -> tokio::task::JoinHandle<()> {
        doze_os::task::spawn(meters::keep(self.clone()))
    }

    /// Where it listens.
    pub fn socket(&self) -> &Path {
        &self.inner.socket
    }

    /// Binds the socket (a leftover file at the path is replaced, as Go's `NewServer` did; its folder is made 0700)
    /// and accepts connections on a task of the daemon's runtime.
    pub fn serve(&self) -> io::Result<Serving> {
        if let Some(dir) = self.inner.socket.parent() {
            doze_os::fs::private_dir(dir)?;
        }
        let _ = std::fs::remove_file(&self.inner.socket);
        let listener = {
            let _in = self.inner.rt.enter();
            Listener::bind(&self.inner.socket)?
        };
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let accept = self
            .inner
            .rt
            .spawn(self.clone().accept_loop(listener, stopped));
        Ok(Serving {
            daemon: self.clone(),
            accept: Mutex::new(Some(accept)),
            stop,
        })
    }

    async fn accept_loop(
        self,
        listener: Listener,
        mut stopped: tokio::sync::watch::Receiver<bool>,
    ) {
        // Every connection's requests and streams together, those of clients that have gone included.
        let all = Arc::new(tokio::sync::Semaphore::new(self.limits.all_in_flight));
        let turning = Arc::new(AtomicUsize::new(0));
        loop {
            let accepted = tokio::select! {
                a = listener.accept() => a,
                () = stop_asked(&mut stopped) => return,
            };
            if self.inner.stopping.load(Ordering::SeqCst) {
                return;
            }
            match accepted {
                Ok((r, w)) => {
                    let open = Open::count(&self.inner.open);
                    if open.0 > self.limits.connections {
                        let held = open.0 - 1;
                        // Its slot goes now, not after telling it why.
                        drop(open);
                        let telling = Open::count(&turning);
                        if telling.0 > TURNING_AWAY {
                            // Enough are being told already: this one is closed at once (dropping its halves).
                            continue;
                        }
                        tracing::warn!("control: {held} connections open; turning one away");
                        doze_os::task::spawn(async move {
                            session::turn_away(r, w, held).await;
                            drop(telling);
                        });
                        continue;
                    }
                    // Shared with the connection's requests and streams: a request that outlives its client keeps the
                    // slot until it ends, so the connection cap bounds what clients that have gone left running.
                    let open = Arc::new(open);
                    let leaves = self.inner.leaves.subscribe();
                    let all = Arc::clone(&all);
                    doze_os::task::spawn(session::serve(self.clone(), r, w, open, all, leaves));
                }
                Err(err) => {
                    tracing::warn!("control: accept: {err}");
                    // Out of descriptors, most likely: wait a moment rather than spin.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    }
}

/// Ends when [`Serving::stop`] is called; never when the [`Serving`] is only dropped (that does not stop it).
async fn stop_asked(stopped: &mut tokio::sync::watch::Receiver<bool>) {
    if stopped.wait_for(|s| *s).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// One open connection (or one being turned away), counted while it lives; a connection's is shared with its
/// requests and streams.
#[derive(Debug)]
pub(crate) struct Open(usize, Arc<AtomicUsize>);

impl Open {
    /// Counts one more; `.0` is how many are open with it.
    pub(crate) fn count(open: &Arc<AtomicUsize>) -> Open {
        Open(open.fetch_add(1, Ordering::SeqCst) + 1, Arc::clone(open))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.1.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Serving {
    /// Stops accepting and removes the socket (Go: on the daemon's context's end). Connections already open end with
    /// their clients; the engine is the caller's to shut down.
    pub fn stop(&self) {
        let inner = &self.daemon.inner;
        inner.stopping.store(true, Ordering::SeqCst);
        // The accept task sees it at once (and is aborted besides, in case its runtime is not running it): the
        // listener closes when the task is dropped, and the path goes now, so no new client finds it.
        let _ = self.stop.send(true);
        if let Some(t) = lock(&self.accept).take() {
            t.abort();
        }
        let _ = std::fs::remove_file(&inner.socket);
    }
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn read<T>(m: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    m.read().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn write<T>(m: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    m.write().unwrap_or_else(PoisonError::into_inner)
}

impl Daemon {
    /// Runs `job`, a long blocking one, on a blocking thread once one of the [`HEAVY`] places is free; `Err` if it
    /// panicked. The job holds its place until it returns, even if the caller stops waiting for it (a cancelled stream):
    /// a blocking job cannot be stopped, so the place is not free until it ends.
    pub(crate) async fn heavy<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, String> {
        let place = Arc::clone(&self.inner.heavy)
            .acquire_owned()
            .await
            .map_err(|e| e.to_string())?;
        doze_os::task::blocking(move || {
            let _place = place;
            job()
        })
        .await
        .map_err(|e| e.to_string())
    }
}
