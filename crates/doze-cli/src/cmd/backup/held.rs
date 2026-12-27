//! Blocks kept still by the daemons that run them, for as long as this is there (the `hold` op): the project's first,
//! whose apps use the shared containers. A daemon hears now and then that this is still at it: it can see a program that has
//! ended, and not one that is stopped where it stands (Ctrl-Z).

use super::Blocks;
use super::blocks::{interrupted, refused};
use crate::diag::{Diagnostic, ids};
use doze_control::{Connection, Error, Request, Response, Stream, StreamEvent, fault};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Far more often than a daemon needs it (`hold.rs` there).
const SAYS_EVERY: Duration = Duration::from_secs(10);
const STEP: Duration = Duration::from_millis(100);
/// What was stopped may take long to be ready again: a daemon gives each its own time, and this only ends a wait for a
/// daemon that says nothing at all.
const BACK_WITHIN: Duration = Duration::from_secs(900);

pub(crate) struct Held {
    all: Vec<One>,
    /// What each daemon said of the data.
    pub(crate) notes: Vec<String>,
    since: Instant,
}

/// What one daemon holds.
struct One {
    conn: Connection,
    stream: Stream,
    word: String,
    /// Ends the thread that says that this is there.
    _says: mpsc::Sender<()>,
}

/// How it is again after.
#[derive(Debug, Default)]
pub(crate) struct Back {
    pub(crate) awake: Vec<String>,
    pub(crate) trouble: String,
    pub(crate) away: Duration,
}

/// Stops the blocks and what uses them; `replaces`: their data goes.
pub(crate) fn hold(blocks: &Blocks, replaces: bool) -> Result<Held, Diagnostic> {
    let mut held = Held {
        all: Vec::new(),
        notes: Vec::new(),
        since: Instant::now(),
    };
    let names: Vec<String> = blocks.all.iter().map(|b| b.name.clone()).collect();
    held.add(blocks, &blocks.ask.conn, &names, replaces)?;
    let shared: Vec<String> = blocks
        .all
        .iter()
        .filter(|b| !b.shared.is_empty())
        .map(|b| b.shared.clone())
        .collect();
    match &blocks.shared {
        Some(conn) if !shared.is_empty() => held.add(blocks, conn, &shared, replaces)?,
        None if !shared.is_empty() => {
            return Err(Diagnostic::new(
                ids::DAEMON_REFUSED,
                "doze's daemon for shared containers is not running",
            )
            .fix("try again"));
        }
        _ => {}
    }
    Ok(held)
}

impl Held {
    fn add(
        &mut self,
        blocks: &Blocks,
        conn: &Connection,
        names: &[String],
        replaces: bool,
    ) -> Result<(), Diagnostic> {
        let doing = if replaces { "restore" } else { "backup" };
        let who = format!("doze {doing}, pid {}", std::process::id());
        let stream = conn.stream(Request::hold(names, replaces, &who));
        let stream = stream.map_err(|e| refused(&e))?;
        loop {
            if blocks.ask.raised() {
                return Err(interrupted());
            }
            match stream.next_timeout(STEP) {
                None => {}
                Some(StreamEvent::Frame(f)) => {
                    if let Some(r) = f.response {
                        self.notes.extend(r.notes);
                        let says = says(conn.clone(), r.result.clone()).map_err(|e| {
                            Diagnostic::new(ids::HOME_UNUSABLE, format!("no thread: {e}"))
                        })?;
                        self.all.push(One {
                            conn: conn.clone(),
                            stream,
                            word: r.result,
                            _says: says,
                        });
                        return Ok(());
                    }
                }
                Some(StreamEvent::End(why)) => {
                    let why = why.unwrap_or_else(|| "the daemon ended it".into());
                    return Err(Diagnostic::new(ids::DAEMON_REFUSED, why)
                        .note("nothing was copied or replaced"));
                }
                Some(StreamEvent::Lost(why)) => {
                    return Err(Diagnostic::new(ids::DAEMON_UNREADABLE, why));
                }
            }
        }
    }

    /// A daemon holds them no longer: it was stopped, or its connection was cut.
    pub(crate) fn lost(&self) -> bool {
        self.all
            .iter()
            .any(|o| o.stream.frames().is_closed() || !o.stream.frames().is_empty())
    }

    /// All of it is held, and each daemon has just said so: one may have let go, and this not have heard of it yet.
    pub(crate) fn holds(&self) -> bool {
        let says = |o: &One| o.conn.call(Request::holding(&o.word)).is_ok();
        !self.lost() && self.all.iter().all(says)
    }

    /// Ends it, the shared containers first, and waits until what was awake is again.
    pub(crate) fn release(self) -> Back {
        let mut back = Back::default();
        let mut trouble = Vec::new();
        for one in self.all.into_iter().rev() {
            let end = Request::release(&one.word);
            match one.conn.call_with(end, Some(BACK_WITHIN)) {
                Ok(Response { lines, result, .. }) => {
                    back.awake.extend(lines);
                    trouble.extend(Some(result).filter(|r| !r.is_empty()));
                }
                // It let go of it by itself, and woke what was awake.
                Err(Error::Daemon { code, .. }) if code == fault::NOT_FOUND => {}
                Err(e) => trouble.push(e.to_string()),
            }
            drop(one);
        }
        back.trouble = trouble.join(". ");
        back.away = self.since.elapsed();
        back
    }
}

/// Says to the daemon of `conn` that who holds by `word` is there, until what this answers is dropped.
fn says(conn: Connection, word: String) -> std::io::Result<mpsc::Sender<()>> {
    let (ends, ended) = mpsc::channel::<()>();
    let say = move || {
        while ended.recv_timeout(SAYS_EVERY) == Err(mpsc::RecvTimeoutError::Timeout) {
            // One that is not heard shows in the stream.
            let _ = conn.call(Request::holding(&word));
        }
    };
    std::thread::Builder::new()
        .name("holding".into())
        .spawn(say)?;
    Ok(ends)
}

#[cfg(all(test, unix))]
impl Held {
    /// One daemon's, by `word`, heard from by `stream`.
    pub(super) fn by(conn: Connection, stream: Stream, word: &str) -> Held {
        let one = One {
            conn,
            stream,
            word: word.to_owned(),
            _says: mpsc::channel().0,
        };
        Held {
            notes: Vec::new(),
            all: vec![one],
            since: Instant::now(),
        }
    }
}
