//! Follows a container's output for its process (`run.rs`) until the container ends: each line of this start is passed
//! on once (`output.rs`), over an engine that goes away and comes back too.
//!
//! What a container prints before it is followed, or in its last moment, is in the engine's log by the time it can be
//! asked for. So the output is asked for from a place in the log, never from "now"; and an end counts only once the log
//! was read after it.

use super::engine;
use super::output::{Cursor, Piece, Reader, Took, Window};
use doze_containers_client::Client;
use doze_containers_proto::Fault;
use doze_containers_proto::control::{Answer, ContainerPhase, ContainerView, Op};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The first wait before a container that still runs is looked at again when its output ended (its process may not have
/// begun to print, or the engine went away), doubled up to [`AGAIN_MAX`].
const AGAIN: Duration = Duration::from_millis(10);
const AGAIN_MAX: Duration = Duration::from_secs(1);
/// How long an engine that went away (restarted: it takes its running VM and containers up again) is waited for before
/// this process gives up on its container. Giving up leaves the container running with no process of the stack's, so
/// the stack's daemon takes such a one up again.
const PATIENCE: Duration = Duration::from_secs(120);
/// How long the engine is waited for once the container sleeps, for the last of its output.
const LAST: Duration = Duration::from_secs(2);

/// Where the output goes: which stream, and its bytes.
type Say = Box<dyn FnMut(u8, &[u8]) + Send>;

/// One container's output, followed.
pub(super) struct Follower {
    socket: PathBuf,
    name: String,
    patience: Duration,
    passed: Mutex<Passed>,
}

struct Passed {
    cursor: Cursor,
    say: Say,
    /// The container sleeps: [`Follower::finish`] reads the last of it, and the follower passes nothing on any more.
    over: bool,
}

/// One reading of the output.
#[derive(Debug, Clone, Copy)]
struct Reading {
    tty: bool,
    /// The container's process has ended: what is there is all there is.
    ended: bool,
    /// By [`Follower::finish`].
    last: bool,
}

impl Follower {
    pub(super) fn new(
        socket: &Path,
        name: &str,
        from: Cursor,
        say: impl FnMut(u8, &[u8]) + Send + 'static,
    ) -> Self {
        Self {
            socket: socket.to_owned(),
            name: name.to_owned(),
            patience: PATIENCE,
            passed: Mutex::new(Passed {
                cursor: from,
                say: Box::new(say),
                over: false,
            }),
        }
    }

    fn passed(&self) -> MutexGuard<'_, Passed> {
        self.passed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Passes its output on until it ends; then its exit code (a code past 255 is 1, as a shell has it), or `None` for
    /// one stopped by someone, not by itself.
    pub(super) fn follow(&self) -> Result<Option<u8>, String> {
        let mut again = AGAIN;
        loop {
            let mut c = patiently(&self.socket, self.patience)?;
            let before = self.passed().cursor.clone();
            match self.look(&mut c) {
                Ok(Some(ended)) => return Ok(exit(&ended)),
                Ok(None) => {}
                Err(_) if c.is_lost() => {}
                Err(why) => return Err(why),
            }
            if self.passed().cursor != before {
                again = AGAIN;
            }
            std::thread::sleep(again);
            again = (again * 2).min(AGAIN_MAX);
        }
    }

    /// Waits, in a read, for as long as there is an engine: why there is none. For a container that someone stopped, whose
    /// process the stack's daemon ends as it follows that engine: with both gone nobody would. `None`: that engine is there
    /// and cannot be waited on.
    pub(super) fn until_no_engine(&self) -> Option<String> {
        loop {
            let mut c = match patiently(&self.socket, self.patience) {
                Ok(c) => c,
                Err(why) => return Some(why),
            };
            let _ = c.events(None, |_| true);
            if !c.is_lost() {
                return None;
            }
            std::thread::sleep(AGAIN_MAX);
        }
    }

    /// Reads its output until that ends; the container, if it had ended before and all of its output was read.
    fn look(&self, c: &mut Client) -> Result<Option<ContainerView>, String> {
        let Some(v) = engine::inspect(c, &self.name)? else {
            return Err(format!("{} is gone", self.name));
        };
        let reading = Reading {
            tty: v.request.tty,
            ended: matches!(v.phase, ContainerPhase::Exited | ContainerPhase::Created),
            last: false,
        };
        let whole = self
            .read(c, reading)
            .map_err(|f| engine::said("its output", &f))?;
        Ok((reading.ended && whole).then_some(v))
    }

    /// The container sleeps: passes on what it printed last, which the follower may not have come to yet.
    pub(super) fn finish(&self) {
        self.passed().over = true;
        let Ok(mut c) = engine::connect_within(&self.socket, LAST) else {
            return;
        };
        if let Ok(Some(v)) = engine::inspect(&mut c, &self.name) {
            let reading = Reading {
                tty: v.request.tty,
                ended: true,
                last: true,
            };
            let _ = self.read(&mut c, reading);
        }
    }

    /// Asks for the newest records, further back until they reach what was passed on, and passes on what is new.
    /// Whether it had all there was; a stream may break.
    fn read(&self, c: &mut Client, reading: Reading) -> Result<bool, Fault> {
        let mut window = Window::new(&self.passed().cursor);
        loop {
            let op = Op::ContainerLogs {
                container: self.name.clone(),
                follow: !reading.last,
                tail: window.asked(),
                timestamps: true,
            };
            let Answer::Stream(ticket) = c.call(op)? else {
                return Ok(false);
            };
            let Ok(stream) = c.open(&ticket) else {
                return Ok(false);
            };
            if reading.last {
                let _ = stream.set_read_timeout(Some(LAST));
            }
            let mut reader = Reader::new(!reading.tty);
            match self.copy(stream, &mut reader, &mut window, reading) {
                Took::All => return Ok(reader.is_whole()),
                Took::Cut => window = window.further(),
            }
        }
    }

    /// Passes on what is new of one answer, until it ends or did not reach back far enough.
    fn copy(
        &self,
        mut from: impl Read,
        reader: &mut Reader,
        window: &mut Window,
        reading: Reading,
    ) -> Took {
        let mut buf = vec![0u8; 16 << 10];
        let mut new: Vec<Piece> = Vec::new();
        loop {
            let n = match from.read(&mut buf) {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Ok(n) => n,
                Err(_) => 0,
            };
            let mut passed = self.passed();
            if passed.over && !reading.last {
                return Took::All;
            }
            let got = buf.get(..n).unwrap_or_default();
            let took = reader.take(
                got,
                n == 0 && reading.ended,
                (&mut passed.cursor, window),
                &mut new,
            );
            for (stream, text) in new.drain(..) {
                (passed.say)(stream, &text);
            }
            if n == 0 || took == Took::Cut {
                return took;
            }
        }
    }
}

#[cfg(test)]
impl Follower {
    pub(super) fn with_patience(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }
}

/// The exit code of one that has ended by itself.
fn exit(v: &ContainerView) -> Option<u8> {
    let code = v.exit_code.and_then(|c| u8::try_from(c).ok()).unwrap_or(1);
    v.stopped_by.is_none().then_some(code)
}

/// A connection to the engine, waiting up to `patience` for one that went away to come back.
fn patiently(socket: &Path, patience: Duration) -> Result<Client, String> {
    let until = Instant::now() + patience;
    loop {
        match engine::connect(socket) {
            Ok(c) => return Ok(c),
            Err(e) if Instant::now() >= until => return Err(e),
            Err(_) => std::thread::sleep(AGAIN_MAX),
        }
    }
}
