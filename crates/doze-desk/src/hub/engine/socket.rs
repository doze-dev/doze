//! The engine hub's socket side (Unix: the engine's control socket is a Unix socket): following its events,
//! sampling its meters, and one ask on a connection of its own.

use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use doze_containers_client::control::{Answer, EventKind, Op};
use doze_containers_client::{Client, Fault};
use doze_containers_view::fold::Snapshot;

use super::{dial, now_ms};
use crate::changed::{Changed, Parts};
use crate::coalesce::Input;
use crate::containers::Reach;
use crate::containers::logs::LogRead;
use crate::hub::Shared;
use crate::stack::lock;

/// The wait before the first redial, doubled up to [`REDIAL_MAX`].
const REDIAL: Duration = Duration::from_secs(1);
/// The longest wait between redials: an engine that is not installed costs one failed `connect` this often.
const REDIAL_MAX: Duration = Duration::from_secs(30);
/// How often the meters are sampled while a window shows, in milliseconds.
const STATS_EVERY_MS: u32 = 2000;

/// One connection's life: from where the app's model left (`next`), or from the engine read whole when it has
/// nothing yet or the engine no longer holds that far back, then every event until the engine goes or the hub does.
/// A list is read on a new connection only, and only when resuming cannot be exact (`Client::follow`).
fn follow(weak: &Weak<Shared>, socket: &Path) -> bool {
    let Ok(mut c) = dial::follow(socket) else {
        return false;
    };
    let next = {
        let Some(shared) = weak.upgrade() else {
            return true;
        };
        let mut state = lock(&shared.engine);
        let next = state.next;
        // Resuming, it answers now; a read says so once it has been read.
        state.heard_ms = now_ms(&shared);
        if next.is_some() && state.reach != Reach::Connected {
            state.hangs_since = None;
            state.reach = Reach::Connected;
            drop(state);
            tell(&shared);
        }
        next
    };
    let read = |c: &mut Client| -> Result<Option<u64>, Fault> {
        let s = Snapshot::read(|op| c.call(op))?;
        let seq = s.engine.seq;
        let Some(shared) = weak.upgrade() else {
            return Ok(seq);
        };
        let at = now_ms(&shared);
        let mut state = lock(&shared.engine);
        state.load(s, at);
        (state.heard_ms, state.hangs_since) = (at, None);
        state.reach = Reach::Connected;
        drop(state);
        tell(&shared);
        Ok(seq)
    };
    let _ = c.follow(next, read, |event| {
        let Some(shared) = weak.upgrade() else {
            return false;
        };
        if let EventKind::ExecExited {
            stream, exit_code, ..
        } = &event.kind
        {
            let ended = lock(&shared.shells).0.remove(&stream.0);
            if let Some(ended) = ended {
                ended(*exit_code);
            }
        }
        let mut state = lock(&shared.engine);
        state.heard_ms = now_ms(&shared);
        let back = state.answers();
        let changed = state.apply(&event) || back;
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
#[allow(clippy::disallowed_methods, reason = "the engine's own thread")]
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
        // Looked at before the lock is taken, which the window takes too.
        let stopped = match socket.exists() {
            true => Reach::Stopped,
            false => Reach::NoEngine,
        };
        {
            let mut state = lock(&shared.engine);
            let before = state.reach;
            if connected {
                state.lost();
                wait = REDIAL;
            } else if state.reach != Reach::Lost {
                state.reach = stopped;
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
        if watching && let Ok(mut c) = dial::follow(socket) {
            // The VM's footprint comes in each sample (a sample comes only while the VM is awake).
            let _ = c.stats(Some(STATS_EVERY_MS), |_, sample| {
                let Some(shared) = weak.upgrade() else {
                    return false;
                };
                let at = now_ms(&shared);
                let mut state = lock(&shared.engine);
                state.heard_ms = at;
                let back = state.answers();
                let changed = state.measured(&sample, at);
                drop(state);
                if back {
                    tell(&shared);
                }
                if changed {
                    tell_meters(&shared);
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
pub(in crate::hub) fn tell(shared: &Shared) {
    let _ = shared.input.try_send(Input::Changed(Changed {
        key: None,
        parts: Parts::ENGINE,
    }));
}

/// Tells the hub's loop that the engine's meters moved: figures, not a change of state.
fn tell_meters(shared: &Shared) {
    let _ = shared.input.try_send(Input::Changed(Changed {
        key: None,
        parts: Parts::ENGINE_METERS,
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

/// One operation on a connection of its own, and the engine's answer. What it changes comes back as the engine's
/// events (a volume removed, a clean-up's images): nothing is read again here.
pub(super) fn ask(socket: &Path, op: Op) -> Result<Answer, String> {
    crate::drawing::not_here("the engine is asked");
    let mut c = dial::act(socket)?;
    c.call(op).map_err(|f| f.message)
}

/// Whether it answers what it only has to look up.
pub(in crate::hub) fn answers(socket: &Path) -> bool {
    let Ok(mut c) = dial::ask(socket) else {
        return false;
    };
    c.call(Op::EngineStatus).is_ok() || !c.is_lost()
}

/// The container `name` as the engine has it now, on a connection of its own; `None` when no daemon runs (one is
/// never started for it), nothing answers, or it has none by that name.
pub(super) fn inspect(socket: &Path, name: &str) -> Option<doze_containers_view::Container> {
    crate::drawing::not_here("the engine is asked");
    if !daemon_runs(socket) {
        return None;
    }
    let mut c = dial::look(socket).ok()?;
    match c.call(Op::ContainerInspect {
        container: name.to_owned(),
    }) {
        Ok(Answer::Container(v)) => Some((*v).into()),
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
) -> Result<LogRead, String> {
    if !daemon_runs(socket) {
        return Err("the containers engine is not running".to_owned());
    }
    let mut c = dial::look(socket)?;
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
    // macOS refuses a limit once the other side has closed, with what it wrote still to be read: such a read waits for
    // nobody, so it needs none.
    match stream.set_read_timeout(Some(Duration::from_secs(5))) {
        Err(e) if e.kind() != ErrorKind::InvalidInput => return Err(not_read(&e)),
        _ => Ok(read_log(&mut stream, framed)),
    }
}

/// The lines of a log to its end. What came before a read that failed, or one that took too long, stays, and says that it
/// is not all.
fn read_log(from: &mut impl Read, framed: bool) -> LogRead {
    let mut feed = doze_containers_tui::Feed::new(framed);
    let (mut lines, mut buf) = (Vec::new(), vec![0u8; 16 << 10]);
    let unread = loop {
        match from.read(&mut buf) {
            Ok(0) => break None,
            Ok(n) => lines.extend(feed.push(buf.get(..n).unwrap_or_default())),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => break Some(not_read(&e)),
        }
    };
    LogRead { lines, unread }
}

fn not_read(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => {
            "the log could not be read to its end: the containers engine sent no more of it"
                .to_owned()
        }
        _ => format!("the log could not be read to its end: {e}"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::read_log;
    use std::io::{self, Read, Write as _};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use crate::containers::Reach;
    use crate::hub::{EngineSource, Hub, Options};

    /// The engine wrote the log and closed before the first read: on macOS the limit is refused then, and the log is there.
    #[test]
    fn a_log_whose_writer_has_gone_is_read_whole() {
        let (mut theirs, mut ours) = UnixStream::pair().unwrap();
        theirs.write_all(b"one\ntwo\n").unwrap();
        drop(theirs);
        let _ = ours.set_read_timeout(Some(Duration::from_secs(5)));
        let read = read_log(&mut ours, false);
        assert_eq!((read.lines.len(), read.unread), (2, None));
    }

    /// Neither a limit that passed nor an error is the end of the log.
    #[test]
    fn a_log_that_stops_coming_is_not_taken_for_all_of_it() {
        let (mut theirs, mut ours) = UnixStream::pair().unwrap();
        ours.set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        theirs.write_all(b"one\n").unwrap();
        let read = read_log(&mut ours, false);
        assert_eq!(read.lines.len(), 1);
        assert!(read.unread.unwrap().contains("sent no more"));

        struct Breaks(u8);
        impl Read for Breaks {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                self.0 += 1;
                Err(match self.0 {
                    1 => io::ErrorKind::Interrupted,
                    _ => io::ErrorKind::ConnectionReset,
                }
                .into())
            }
        }
        let read = read_log(&mut Breaks(0), false);
        assert!(read.lines.is_empty());
        assert!(read.unread.unwrap().contains("could not be read"));
    }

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
