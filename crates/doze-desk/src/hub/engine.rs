//! The engine hub: the app's one view of the containers engine. A thread follows the engine's `events` and
//! folds them into an [`EngineState`]; a second samples `stats` while a window shows; a person's asks go on a
//! short-lived connection of their own.
//!
//! The app never wakes the engine by looking. Everything read here is from what the engine keeps
//! (`engine.status`, `container.list`, `image.list`, `volume.list`, `disk.usage`, a dry `disk.reclaim`, `events`,
//! `stats`), none of which wakes the VM. Only [`Hub::engine_ask`] (a person asked) and [`Hub::engine_hint`] (the
//! Containers tab was opened: a hint) send anything that does.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use doze_containers_client::control::{Answer, Event, EventKind, Op, PullProgress};
use doze_containers_client::{Client, Fault};

use super::{Hub, Shared};
use crate::changed::{Changed, Parts};
use crate::coalesce::Input;
use crate::containers::{Ask, EngineState, Reach};
use crate::stack::lock;

/// Where the hub hears the engine from.
#[derive(Debug, Clone, Default)]
pub enum EngineSource {
    /// Nowhere: the app shows no engine.
    #[default]
    Off,
    /// A state given whole (a shot's fixture, a test).
    Fixed(Box<EngineState>),
    /// The engine's control socket.
    Socket(PathBuf),
}

impl EngineSource {
    /// The engine's control socket under the doze home `home`, where its daemon listens.
    #[must_use]
    pub fn under(home: &Path) -> EngineSource {
        let dirs = doze_containers_client::dirs::Dirs::under(home, &std::env::temp_dir());
        EngineSource::Socket(doze_containers_client::socket(&dirs.run))
    }
}

/// The wait before the first redial, doubled up to [`REDIAL_MAX`].
const REDIAL: Duration = Duration::from_secs(1);
/// The longest wait between redials: an engine that is not installed costs one failed `connect` this often.
const REDIAL_MAX: Duration = Duration::from_secs(30);
/// How often the meters are sampled while a window shows, in milliseconds.
const STATS_EVERY_MS: u32 = 2000;

fn who() -> (&'static str, &'static str) {
    ("app", env!("CARGO_PKG_VERSION"))
}

fn connect(socket: &Path) -> Option<Client> {
    let (name, version) = who();
    Client::connect_as(socket, name, version).ok()
}

/// What the engine keeps, read whole: the lists a new connection starts from. None of these wakes anything.
fn snapshot(c: &mut Client, state: &mut EngineState, now_ms: u64) -> Result<(), Fault> {
    if let Answer::Engine(v) = c.call(Op::EngineStatus)? {
        state.engine = None;
        state.set_engine(v, now_ms);
    }
    if let Answer::Containers(list) = c.call(Op::ContainerList)? {
        state.containers = list;
    }
    stock(c, state)
}

/// The images, the volumes and the disk: read again when a pull ends or a container goes.
fn stock(c: &mut Client, state: &mut EngineState) -> Result<(), Fault> {
    if let Answer::Images(list) = c.call(Op::ImageList)? {
        state.images = list;
    }
    if let Answer::Volumes(list) = c.call(Op::VolumeList)? {
        state.volumes = list;
    }
    if let Answer::Disk(d) = c.call(Op::DiskUsage)? {
        state.disk = Some(d);
    }
    let dry = Op::DiskReclaim {
        dry_run: true,
        volumes: false,
    };
    if let Answer::Reclaimed(r) = c.call(dry)? {
        state.dry_run = Some(r);
    }
    Ok(())
}

fn changes_stock(e: &Event) -> bool {
    matches!(
        e.kind,
        EventKind::Pull(PullProgress::Ready(_)) | EventKind::ContainerRemoved { .. }
    )
}

fn now_ms(shared: &Shared) -> u64 {
    shared
        .o
        .clock
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn tell(shared: &Shared) {
    let _ = shared.input.try_send(Input::Changed(Changed {
        key: None,
        parts: Parts::ENGINE,
    }));
}

/// One connection's life: the lists, then every event until the engine goes or the hub does.
fn follow(weak: &Weak<Shared>, socket: &Path) -> bool {
    let (Some(mut events), Some(mut asks)) = (connect(socket), connect(socket)) else {
        return false;
    };
    {
        let Some(shared) = weak.upgrade() else {
            return true;
        };
        let mut state = lock(&shared.engine);
        let at = now_ms(&shared);
        if snapshot(&mut asks, &mut state, at).is_err() {
            return false;
        }
        state.reach = Reach::Connected;
        drop(state);
        tell(&shared);
    }
    let _ = events.events(None, |event| {
        let Some(shared) = weak.upgrade() else {
            return false;
        };
        let mut state = lock(&shared.engine);
        let mut changed = state.apply(&event);
        if changes_stock(&event) {
            changed |= stock(&mut asks, &mut state).is_ok();
        }
        drop(state);
        if changed {
            tell(&shared);
        }
        true
    });
    true
}

/// Whether the engine's daemon runs: it holds `daemon.lock` beside its socket for as long as it lives (the test
/// the engine's own doctor makes). A shared lock that cannot be had means a daemon has it; one that can is let go
/// at once, and a daemon starting at that instant tries again.
fn daemon_runs(socket: &Path) -> bool {
    let Some(file) = socket
        .parent()
        .and_then(|run| std::fs::File::open(run.join("daemon.lock")).ok())
    else {
        return false;
    };
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => false,
    }
}

/// Follows the engine until the hub goes: dials, follows, and dials again after a wait that grows while nothing
/// answers. The hub never starts the daemon: where launchd holds the engine's socket a `connect` would start
/// it, so the hub dials only while a daemon already runs ([`daemon_runs`]) and otherwise looks again later. A
/// connection held keeps a running daemon up (a few megabytes: what "the engine asleep" costs); it starts no VM.
fn run(weak: &Weak<Shared>, socket: &Path) {
    let mut wait = REDIAL;
    loop {
        let connected = daemon_runs(socket) && follow(weak, socket);
        let Some(shared) = weak.upgrade() else {
            return;
        };
        {
            let mut state = lock(&shared.engine);
            let before = state.reach;
            if connected {
                state.lost();
                wait = REDIAL;
            } else if state.reach != Reach::Lost {
                state.reach = Reach::NoEngine;
            }
            if state.reach != before {
                tell(&shared);
            }
        }
        let alive = shared.alive.clone();
        drop(shared);
        if crate::select::block_on(alive.recv(), Some(Instant::now() + wait)).is_some() {
            return;
        }
        wait = (wait * 2).min(REDIAL_MAX);
    }
}

/// Samples the meters while a window shows. `stats` keeps neither the VM nor the daemon up, and says nothing
/// while the VM sleeps.
fn meter(weak: &Weak<Shared>, socket: &Path) {
    loop {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        let alive = shared.alive.clone();
        // Connected means a daemon answered the events thread: the meters never dial one that does not run.
        let watching =
            !lock(&shared.inner).hidden && lock(&shared.engine).reach == Reach::Connected;
        drop(shared);
        if watching && let Some(mut c) = connect(socket) {
            let _ = c.stats(Some(STATS_EVERY_MS), |_, sample| {
                let Some(shared) = weak.upgrade() else {
                    return false;
                };
                if lock(&shared.engine).measured(&sample) {
                    tell(&shared);
                }
                !lock(&shared.inner).hidden
            });
        }
        if crate::select::block_on(alive.recv(), Some(Instant::now() + REDIAL)).is_some() {
            return;
        }
    }
}

pub(super) fn start(shared: &Arc<Shared>) {
    match &shared.o.engine {
        EngineSource::Off => {}
        EngineSource::Fixed(state) => *lock(&shared.engine) = state.as_ref().clone(),
        EngineSource::Socket(socket) => {
            for (name, f) in [
                ("doze-desk engine", run as fn(&Weak<Shared>, &Path)),
                ("doze-desk engine meters", meter),
            ] {
                let (weak, socket) = (Arc::downgrade(shared), socket.clone());
                let _ = thread::Builder::new()
                    .name(name.into())
                    .spawn(move || f(&weak, &socket));
            }
        }
    }
}

fn op(ask: Ask, target: &str, force: bool) -> Op {
    let container = target.to_owned();
    match ask {
        Ask::Start => Op::ContainerStart { container },
        Ask::Stop => Op::ContainerStop {
            container,
            grace_secs: None,
        },
        Ask::Remove => Op::ContainerRemove {
            container,
            force,
            volumes: false,
        },
        Ask::WakeEngine => Op::EngineWake,
        Ask::SleepEngine => Op::EngineStop { force, exit: false },
        Ask::Clean => Op::DiskReclaim {
            dry_run: false,
            volumes: false,
        },
    }
}

impl Hub {
    /// Now, in milliseconds since the epoch: the clock the engine's times are read against.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        now_ms(&self.shared)
    }

    /// The engine as last heard.
    #[must_use]
    pub fn engine(&self) -> EngineState {
        lock(&self.shared.engine).clone()
    }

    fn engine_socket(&self) -> Result<&Path, String> {
        match &self.shared.o.engine {
            EngineSource::Socket(s) => Ok(s),
            EngineSource::Off | EngineSource::Fixed(_) => {
                Err("no containers engine is connected".to_owned())
            }
        }
    }

    /// Asks the engine for `ask` on `target` (a container's name; empty for the engine), on a connection of its
    /// own, and waits for its answer: call it off the UI thread. `force` is the person's yes to what the ask
    /// would stop. The answer's own changes arrive as events.
    ///
    /// # Errors
    /// The engine's refusal in its own words, or that nothing answers.
    pub fn engine_ask(&self, ask: Ask, target: &str, force: bool) -> Result<(), String> {
        let socket = self.engine_socket()?;
        let (name, version) = who();
        let mut c = Client::connect_as(socket, name, version).map_err(|e| e.to_string())?;
        c.call(op(ask, target, force))
            .map(|_| ())
            .map_err(|f| f.message)
    }

    /// The Containers tab was opened: wake the engine early if it sleeps and holds containers, so that it is
    /// ready by the time a person clicks. A hint: it waits for nothing and says nothing if it fails.
    pub fn engine_hint(&self) {
        let asleep_with_containers = {
            let state = lock(&self.shared.engine);
            !state.containers.is_empty()
                && state
                    .engine
                    .as_ref()
                    .is_some_and(|v| v.vm == doze_containers_client::control::VmPhase::Asleep)
        };
        if !asleep_with_containers {
            return;
        }
        let hub = self.clone();
        let _ = thread::Builder::new()
            .name("doze-desk engine hint".into())
            .spawn(move || {
                let _ = hub.engine_ask(Ask::WakeEngine, "", false);
            });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;
    use crate::containers::fixtures::{day, evening};
    use crate::hub::Options;

    fn hub(engine: EngineSource) -> Hub {
        let mut o = Options::new(std::env::temp_dir().join("doze-desk-no-home"));
        o.engine = engine;
        Hub::new(o)
    }

    #[test]
    fn a_fixed_state_is_what_pages_read_and_nothing_is_asked_of_it() {
        let h = hub(EngineSource::Fixed(Box::new(day())));
        assert_eq!(h.engine(), day());
        assert_eq!(
            h.engine_ask(Ask::Stop, "blog-db-1", false).unwrap_err(),
            "no containers engine is connected"
        );
        h.engine_hint();
        assert_eq!(hub(EngineSource::Off).engine(), EngineState::default());
    }

    #[cfg(unix)]
    #[test]
    fn the_hub_dials_only_a_daemon_that_already_runs() {
        let run = std::env::temp_dir().join(format!("doze-desk-lock-{}", std::process::id()));
        std::fs::create_dir_all(&run).unwrap();
        let socket = run.join("engine.sock");
        assert!(!daemon_runs(&socket), "no lock file: no daemon");
        let held = std::fs::File::create(run.join("daemon.lock")).unwrap();
        assert!(
            !daemon_runs(&socket),
            "a lock nobody holds is a daemon that went"
        );
        held.try_lock().unwrap();
        assert!(daemon_runs(&socket));
        assert!(daemon_runs(&socket), "looking does not take the lock");
        held.unlock().unwrap();
        assert!(!daemon_runs(&socket));
        // A socket with a listener and no daemon behind it (launchd's) is never connected to.
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut o = Options::new(run.join("home"));
        o.engine = EngineSource::Socket(socket.clone());
        let h = Hub::start(o);
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            listener.accept().is_err(),
            "the hub connected to a socket no daemon serves"
        );
        assert_eq!(h.engine().reach, Reach::NoEngine);
        drop(h);
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn each_ask_is_one_operation_and_none_of_the_reads_is_a_wake() {
        assert_eq!(
            op(Ask::Start, "pg", false),
            Op::ContainerStart {
                container: "pg".into()
            }
        );
        assert_eq!(
            op(Ask::SleepEngine, "", true),
            Op::EngineStop {
                force: true,
                exit: false
            }
        );
        assert_eq!(
            op(Ask::Clean, "", false),
            Op::DiskReclaim {
                dry_run: false,
                volumes: false
            }
        );
        assert_eq!(op(Ask::WakeEngine, "", false), Op::EngineWake);
        let evening = evening();
        assert!(evening.engine.is_some());
    }
}
