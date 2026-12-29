//! Reading a container's log at the edge: `container.logs` with follow (it reads the kept log and wakes
//! nothing), the stream's bytes through [`Feed`] to the loop as lines. One screen's logs are read at a time: one
//! container's, or those of every member of a group; starting another, or leaving the screen, closes the streams
//! that were open.

use super::engine::Reach;
use crate::logs::Feed;
use crate::msg::Msg;
use doze_containers_client::LocalStream;
use doze_containers_client::control::{Answer, Op};
use doze_containers_view::logs as words;
use doze_containers_view::top::actions;
use std::fs::File;
use std::io::{ErrorKind, Read as _, Seek as _, SeekFrom, Write as _};
use std::net::Shutdown;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long the reading of a log that is kept whole waits for more of it.
const BOUND: Duration = Duration::from_secs(5);

/// The logs being read, if any are.
#[derive(Debug, Clone, Default)]
pub(super) struct Reading {
    round: Arc<AtomicU64>,
    streams: Arc<Mutex<Vec<LocalStream>>>,
}

impl Reading {
    /// Closes the streams that are open; their threads end without a word.
    pub(super) fn stop(&self) {
        let mut streams = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
        self.round.fetch_add(1, Ordering::Relaxed);
        for stream in streams.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Reads `id`'s log from now on, on a thread of its own, in place of what was read.
    pub(super) fn start(&self, reach: &Reach, id: String, framed: bool) {
        self.stop();
        // After every line of the reading before, which has ended ([`Reading::give`]).
        let _ = reach.tx.send(Msg::LogBegins { id: id.clone() });
        self.also(reach, id, framed);
    }

    /// Whether `send` was let send what reading `round` has read, and could: a reading that was stopped says
    /// nothing more, and none is stopped while it speaks.
    fn give(&self, round: u64, send: impl FnOnce() -> bool) -> bool {
        let _held = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
        self.round.load(Ordering::Relaxed) == round && send()
    }

    /// Reads the logs of every one of `members` (its id, and whether its output is framed) from now on, each on a
    /// thread of its own, in place of what was read.
    pub(super) fn start_all(&self, reach: &Reach, members: &[(String, bool)]) {
        self.stop();
        for (id, framed) in members {
            self.also(reach, id.clone(), *framed);
        }
    }

    /// Reads `id`'s log from now on, on a thread of its own, beside what is being read.
    pub(super) fn also(&self, reach: &Reach, id: String, framed: bool) {
        let round = self.round.load(Ordering::Relaxed);
        let (me, reach) = (self.clone(), reach.clone());
        std::thread::spawn(move || {
            if let Err(why) = me.read(&reach, &id, framed, round) {
                let _ = reach.tx.send(Msg::Refused(why));
            }
            if me.round.load(Ordering::Relaxed) == round {
                let _ = reach.tx.send(Msg::LogEnded { id });
            }
        });
    }

    fn read(&self, reach: &Reach, id: &str, framed: bool, round: u64) -> Result<(), String> {
        let mut client = reach.connect()?;
        let op = Op::ContainerLogs {
            container: id.to_owned(),
            follow: true,
            tail: Some(u64::try_from(words::KEPT).unwrap_or(u64::MAX)),
            timestamps: true,
        };
        let Answer::Stream(ticket) = client.call(op).map_err(|f| f.message)? else {
            return Err("container.logs answered something else".into());
        };
        let stream = client.open(&ticket).map_err(|e| e.to_string())?;
        self.pass_on(stream, framed, round, |lines| {
            let id = id.to_owned();
            let skipped = 0;
            let lines = Msg::LogLines { id, lines, skipped };
            reach.tx.send(lines).is_ok()
        })
    }

    /// Gives each line of `stream` to `each` until it ends, `each` takes no more, or what is read is something else.
    fn pass_on(
        &self,
        mut stream: LocalStream,
        framed: bool,
        round: u64,
        mut each: impl FnMut(Vec<String>) -> bool,
    ) -> Result<(), String> {
        // What ends the reads below, which wait for as long as the container says nothing.
        let copy = stream.try_clone().map_err(|e| e.to_string())?;
        self.streams
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(copy);
        let mut feed = Feed::new(framed);
        let mut buf = vec![0u8; 16 << 10];
        while self.round.load(Ordering::Relaxed) == round {
            let n = match stream.read(&mut buf) {
                Ok(0) => {
                    let last: Vec<String> = feed.rest().into_iter().collect();
                    let _ = last.is_empty() || self.give(round, || each(last));
                    break;
                }
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                // The screen was left: its end was closed here.
                Err(_) if self.round.load(Ordering::Relaxed) != round => break,
                Err(e) => return Err(words::broke_off(&e.to_string())),
            };
            let lines = feed.push(buf.get(..n).unwrap_or_default());
            if !lines.is_empty() && !self.give(round, || each(lines)) {
                break;
            }
        }
        Ok(())
    }
}

/// How much of the end of the engine's log is read when it is opened.
const ENGINE_TAIL: u64 = 256 << 10;
/// How often the engine's log is looked at for more, while its screen is open.
const LOOK: Duration = Duration::from_millis(500);

impl Reading {
    /// Reads the end of the engine's own log from its file and follows it, on a thread of its own, until the
    /// screen is left. It asks the engine for nothing, so it reads with the engine asleep, failed or gone.
    pub(super) fn engine_log(&self, reach: &Reach, path: PathBuf) {
        self.stop();
        let round = self.round.load(Ordering::Relaxed);
        let (me, tx) = (self.clone(), reach.tx.clone());
        let id = crate::logs::ENGINE.to_owned();
        let _ = tx.send(Msg::LogBegins { id: id.clone() });
        std::thread::spawn(move || {
            let mut file = match File::open(&path) {
                Ok(f) => f,
                Err(e) => {
                    let why = actions::no_engine_log(&path.display().to_string(), &e.to_string());
                    let _ = tx.send(Msg::Refused(why));
                    return;
                }
            };
            let len = file.metadata().map_or(0, |m| m.len());
            let from = len.saturating_sub(ENGINE_TAIL);
            let _ = file.seek(SeekFrom::Start(from));
            let mut feed = Feed::new(false);
            // Opened in the middle of a line: what is left of that line is not shown.
            let mut skip = usize::from(from > 0);
            let mut buf = vec![0u8; 16 << 10];
            while me.round.load(Ordering::Relaxed) == round {
                match file.read(&mut buf) {
                    Ok(0) => std::thread::sleep(LOOK),
                    Ok(n) => {
                        let mut lines = feed.push(buf.get(..n).unwrap_or_default());
                        let gone = skip.min(lines.len());
                        lines.drain(..gone);
                        skip -= gone;
                        let id = id.clone();
                        if lines.is_empty() {
                            continue;
                        }
                        let skipped = 0;
                        let send = || tx.send(Msg::LogLines { id, lines, skipped }).is_ok();
                        if !me.give(round, send) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
        });
    }
}

/// Reads the last lines of `id`'s kept log once (no follow: it wakes nothing), on a thread of its own, for why it
/// stopped. A log that cannot be read is said to be that, never to be empty.
pub(super) fn why(reach: &Reach, id: String, framed: bool) {
    let reach = reach.clone();
    std::thread::spawn(move || {
        let lines = tail(&reach, &id, framed);
        let _ = reach.tx.send(Msg::WhyLines { id, lines });
    });
}

fn tail(reach: &Reach, id: &str, framed: bool) -> Result<Vec<String>, String> {
    let mut client = reach.connect()?;
    let op = Op::ContainerLogs {
        container: id.to_owned(),
        follow: false,
        tail: Some(doze_containers_view::why::TAIL),
        timestamps: false,
    };
    let Answer::Stream(ticket) = client.call(op).map_err(|f| f.message)? else {
        return Err("container.logs answered something else".into());
    };
    read_out(client.open(&ticket).map_err(|e| e.to_string())?, framed)
}

/// Every line of `stream`, to its end. The wait is bounded in the read itself: a socket's own timeout cannot be set
/// on macOS once the engine has sent everything and closed.
fn read_out(stream: LocalStream, framed: bool) -> Result<Vec<String>, String> {
    let (mut feed, mut out, mut buf) = (Feed::new(framed), Vec::new(), vec![0u8; 16 << 10]);
    loop {
        match stream.read_within(&mut buf, Some(BOUND)) {
            Ok(0) => {
                out.extend(feed.rest());
                return Ok(out);
            }
            Ok(n) => out.extend(feed.push(buf.get(..n).unwrap_or_default())),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                let secs = BOUND.as_secs();
                return Err(format!("the engine sent nothing more for {secs} s"));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Writes `lines` to `file` in the folder the program was started in, or beside it under a number when it is
/// there already; what to say of it.
pub(super) fn save(file: &str, lines: &[String]) -> Msg {
    let mut text = lines.join("\n");
    text.push('\n');
    let (stem, end) = file.rsplit_once('.').unwrap_or((file, "log"));
    for n in 1..1000 {
        let name = if n == 1 {
            file.to_owned()
        } else {
            format!("{stem}-{n}.{end}")
        };
        match write_new(&name, &text) {
            Ok(()) => return Msg::Said(words::saved(lines.len(), &name)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Msg::Refused(format!("{name} could not be written: {e}")),
        }
    }
    Msg::Refused(format!(
        "{file} is there already, as are its numbered copies"
    ))
}

/// Writes a file that is not there yet.
fn write_new(name: &str, text: &str) -> std::io::Result<()> {
    let mut open = std::fs::OpenOptions::new();
    let mut file = open.write(true).create_new(true).open(name)?;
    file.write_all(text.as_bytes())
}

#[cfg(test)]
#[path = "logs_tests.rs"]
mod tests;
