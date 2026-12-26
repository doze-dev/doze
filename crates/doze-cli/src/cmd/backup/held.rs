//! Blocks kept still by the daemons that run them, for as long as this is there (the `hold` op): the project's first,
//! whose apps use the shared containers.

use super::Blocks;
use super::blocks::{interrupted, refused};
use crate::diag::{Diagnostic, ids};
use doze_control::{Connection, Request, Response, Stream, StreamEvent};
use std::time::{Duration, Instant};

const STEP: Duration = Duration::from_millis(100);
/// What was stopped may take long to be ready again: a daemon gives each its own time, and this only ends a wait for a
/// daemon that says nothing at all.
const BACK_WITHIN: Duration = Duration::from_secs(900);

pub(crate) struct Held {
    all: Vec<(Connection, Stream, String)>,
    since: Instant,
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
        let stream = conn.stream(Request::hold(names, replaces));
        let stream = stream.map_err(|e| refused(&e))?;
        loop {
            if blocks.ask.raised() {
                return Err(interrupted());
            }
            match stream.next_timeout(STEP) {
                None => {}
                Some(StreamEvent::Frame(f)) => {
                    if let Some(r) = f.response {
                        self.all.push((conn.clone(), stream, r.result));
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
            .any(|(_, s, _)| s.frames().is_closed() || !s.frames().is_empty())
    }

    /// Ends it, the shared containers first, and waits until what was awake is again.
    pub(crate) fn release(self) -> Back {
        let mut back = Back::default();
        let mut trouble = Vec::new();
        for (conn, stream, word) in self.all.into_iter().rev() {
            match conn.call_with(Request::release(&word), Some(BACK_WITHIN)) {
                Ok(Response { lines, result, .. }) => {
                    back.awake.extend(lines);
                    trouble.extend(Some(result).filter(|r| !r.is_empty()));
                }
                Err(e) => trouble.push(e.to_string()),
            }
            drop(stream);
        }
        back.trouble = trouble.join(". ");
        back.away = self.since.elapsed();
        back
    }
}
