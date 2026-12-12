//! The engine hub's socket side (Unix: the engine's control socket is a Unix socket): following its events,
//! sampling its meters, and one ask on a connection of its own.

use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use doze_containers_client::control::{Answer, Event, EventKind, Op, PullProgress};
use doze_containers_client::{Client, Fault};

use super::now_ms;
use crate::changed::{Changed, Parts};
use crate::coalesce::Input;
use crate::containers::{EngineState, Reach};
use crate::hub::Shared;
use crate::stack::lock;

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
        state.fronted = crate::machine_names::front_door_port(&shared.o.home).is_some();
        state.reach = Reach::Connected;
        drop(state);
        tell(&shared);
    }
    let _ = events.events(None, |event| {
        let Some(shared) = weak.upgrade() else {
            return false;
        };
        if let EventKind::ExecExited { stream, exit_code } = &event.kind {
            let ended = lock(&shared.shells).0.remove(&stream.0);
            if let Some(ended) = ended {
                ended(*exit_code);
            }
        }
        let mut state = lock(&shared.engine);
        let mut changed = state.apply(&event);
        if changes_stock(&event) {
            changed |= stock(&mut asks, &mut state).is_ok();
        }
        if let EventKind::Container(_) = event.kind {
            state.fronted = crate::machine_names::front_door_port(&shared.o.home).is_some();
        }
        drop(state);
        if changed {
            tell(&shared);
        }
        true
    });
    true
}

pub(super) use doze_containers_client::daemon_runs;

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
        if note_uninstalled(&shared, connected) {
            tell(&shared);
        }
        {
            let mut state = lock(&shared.engine);
            let before = state.reach;
            if connected {
                state.lost();
                wait = REDIAL;
            } else if state.reach != Reach::Lost {
                state.reach = if socket.exists() {
                    Reach::Stopped
                } else {
                    Reach::NoEngine
                };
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

/// While nothing answers, the note that the engine was uninstalled on purpose (one file read per redial); none
/// while it answers. Whether it moved.
fn note_uninstalled(shared: &Shared, connected: bool) -> bool {
    let note = if connected {
        None
    } else {
        doze_containers_client::uninstalled::read(&shared.o.home)
    };
    let mut state = lock(&shared.engine);
    let moved = state.uninstalled != note;
    state.uninstalled = note;
    moved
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
            // The VM's footprint is in the engine's view, which its events send only when its phase moves: read
            // beside each sample (a sample comes only while the VM is awake; reading it wakes nothing).
            let mut viewer = connect(socket);
            let _ = c.stats(Some(STATS_EVERY_MS), |_, sample| {
                let Some(shared) = weak.upgrade() else {
                    return false;
                };
                let view = match viewer.as_mut().map(|v| v.call(Op::EngineStatus)) {
                    Some(Ok(Answer::Engine(v))) => Some(v),
                    _ => None,
                };
                let at = now_ms(&shared);
                let mut state = lock(&shared.engine);
                if let Some(v) = view {
                    state.set_engine(v, at);
                }
                let changed = state.measured(&sample, at);
                drop(state);
                if changed {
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

/// Tells the hub's loop that the engine's state changed.
fn tell(shared: &Shared) {
    let _ = shared.input.try_send(Input::Changed(Changed {
        key: None,
        parts: Parts::ENGINE,
    }));
}

/// Starts the two threads that follow the engine at `socket`.
pub(super) fn start(shared: &Arc<Shared>, socket: &Path) {
    for (name, f) in [
        ("doze-desk engine", run as fn(&Weak<Shared>, &Path)),
        ("doze-desk engine meters", meter),
    ] {
        let (weak, socket) = (Arc::downgrade(shared), socket.to_owned());
        let _ = thread::Builder::new()
            .name(name.into())
            .spawn(move || f(&weak, &socket));
    }
}

/// Whether `op` changes what the engine keeps without an event saying so: a volume removed, and a clean-up (the
/// images it removes are told on the Docker side only), so the hub reads the lists again itself.
pub(super) fn restocks(op: &Op) -> bool {
    matches!(
        op,
        Op::VolumeRemove { .. } | Op::DiskReclaim { dry_run: false, .. }
    )
}

/// One operation on a connection of its own, and the engine's answer. One that sends no event ([`restocks`]) has
/// what the engine keeps read again on the same connection, so the pages, the disk figures and the clean-up card
/// follow.
pub(super) fn ask(shared: &Shared, socket: &Path, op: Op) -> Result<Answer, String> {
    let (name, version) = who();
    let restock = restocks(&op);
    let mut c = Client::connect_as(socket, name, version).map_err(|e| e.to_string())?;
    let answer = c.call(op).map_err(|f| f.message)?;
    let mut fresh = EngineState::default();
    if restock && stock(&mut c, &mut fresh).is_ok() {
        let mut state = lock(&shared.engine);
        state.images = fresh.images;
        state.volumes = fresh.volumes;
        state.disk = fresh.disk;
        state.dry_run = fresh.dry_run;
        drop(state);
        tell(shared);
    }
    Ok(answer)
}

/// The container `name` as the engine has it now, on a connection of its own; `None` when no daemon runs (one is
/// never started for it), nothing answers, or it has none by that name.
pub(super) fn inspect(
    socket: &Path,
    name: &str,
) -> Option<doze_containers_client::control::ContainerView> {
    if !daemon_runs(socket) {
        return None;
    }
    let (who, version) = who();
    let mut c = Client::connect_as(socket, who, version).ok()?;
    match c.call(Op::ContainerInspect {
        container: name.to_owned(),
    }) {
        Ok(Answer::Container(v)) => Some(*v),
        _ => None,
    }
}

/// The last `tail` lines `container` wrote, from the log the engine keeps (`container.logs` without follow: it
/// wakes nothing), as lines safe to draw, each with the time the engine stamped on it in front
/// (`doze_containers_view::logs::stamped` takes it apart). A daemon that does not run is never started for it.
pub(super) fn log(
    socket: &Path,
    container: &str,
    tail: u64,
    framed: bool,
) -> Result<Vec<String>, String> {
    use std::io::Read as _;
    if !daemon_runs(socket) {
        return Err("the containers engine is not running".to_owned());
    }
    let (name, version) = who();
    let mut c = Client::connect_as(socket, name, version).map_err(|e| e.to_string())?;
    let op = Op::ContainerLogs {
        container: container.to_owned(),
        follow: false,
        tail: Some(tail),
        timestamps: true,
    };
    let Answer::Stream(ticket) = c.call(op).map_err(|f| f.message)? else {
        return Err("container.logs answered something else".to_owned());
    };
    let mut stream = c.open(&ticket).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut feed = doze_containers_tui::Feed::new(framed);
    let (mut lines, mut buf) = (Vec::new(), vec![0u8; 16 << 10]);
    while let Ok(n) = stream.read(&mut buf) {
        if n == 0 {
            break;
        }
        lines.extend(feed.push(buf.get(..n).unwrap_or_default()));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use crate::containers::Reach;
    use crate::hub::{EngineSource, Hub, Options};

    /// With nothing answering, the hub reads the note that the engine was uninstalled on purpose (what tells "you
    /// removed it" from "not set up"); a fresh home has none.
    #[test]
    fn the_hub_tells_uninstalled_on_purpose_from_not_set_up() {
        let dir = std::env::temp_dir().join(format!("doze-desk-gone-{}", std::process::id()));
        let home = dir.join("home");
        let record = doze_containers_client::uninstalled::record(&home);
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        let start = || {
            let mut o = Options::new(home.clone());
            o.engine = EngineSource::Socket(dir.join("engine.sock"));
            let h = Hub::start(o);
            std::thread::sleep(std::time::Duration::from_millis(300));
            h
        };
        let h = start();
        assert_eq!(h.engine().reach, Reach::NoEngine);
        assert_eq!(h.engine().uninstalled, None, "not set up");
        drop(h);
        std::fs::write(
            &record,
            r#"{"uninstalled": {"at_ms": 1796947200000, "by": "dzc"}}"#,
        )
        .unwrap();
        let h = start();
        let gone = h.engine().uninstalled.unwrap();
        assert_eq!(
            (gone.day().as_str(), gone.by.as_str()),
            ("2026-12-11", "dzc")
        );
        drop(h);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
