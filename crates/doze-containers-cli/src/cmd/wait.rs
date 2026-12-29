//! A call that may take its time (`engine start`, `start`, `run`, `exec`), made on a thread of its own while this one says
//! what is waited for. A wake is said as every wake is: on a terminal once it is worth noticing (with this machine's usual
//! wake time), cleared when it is over. Anything else is quick, so it is said only once it is late. Piped, both are said
//! past five seconds.

use super::Run;
use super::carry::Came;
use crate::Signal;
use doze_containers_view::Os;
use doze_containers_view::engine;
use doze_containers_view::problem::{Problem, codes};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Under this a wait is not worth a line.
pub(crate) const NOTICEABLE: Duration = Duration::from_millis(300);
/// A call that wakes nothing is late past this.
pub(crate) const LATE: Duration = Duration::from_secs(2);
/// How often a wait looks whether it is to be said by now.
const LOOK: Duration = Duration::from_millis(50);
/// Piped, a wait is said once it passes this.
const PIPED_SAY: Duration = Duration::from_secs(5);

/// Milliseconds, for a document.
pub(crate) fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// What a call is waited for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wait<'a> {
    /// What the engine does meanwhile: `to start web`.
    pub to: &'a str,
    /// The VM, or the container, sleeps.
    pub wakes: bool,
    /// The engine's usual wake, in milliseconds.
    pub usually: Option<u64>,
}

/// Runs `call`, saying the wait while it lasts. Gives back what it answered and how long it took.
pub(crate) fn said<R: Send>(
    x: &mut Run<'_, '_>,
    wait: Wait<'_>,
    call: impl FnOnce() -> R + Send,
) -> Result<(R, Duration), Problem> {
    std::thread::scope(|scope| {
        let started = Instant::now();
        // Hung up on as the call ends, so an answer is had at once.
        let (ends, ended) = mpsc::channel::<()>();
        let call = scope.spawn(move || {
            let _ends = ends;
            call()
        });
        let mut over = |t| ended.recv_timeout(t) != Err(RecvTimeoutError::Timeout);
        let shown = say(x, wait, started, &mut over);
        let answer = call
            .join()
            .map_err(|_| Problem::new(codes::BUG, "the wake's thread failed"))?;
        clear(x, shown);
        Ok((answer, started.elapsed()))
    })
}

/// What was heard while waiting for something the engine says by itself.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard<T> {
    Said(T),
    /// This run was told to end.
    Told(Signal),
    /// Nothing, in the time it had, or the engine went.
    Nothing,
}

/// Waits for `from`, for `limit` at most, saying so once that takes long; `came`: what asks this run to end.
pub(crate) fn heard<T>(
    x: &mut Run<'_, '_>,
    to: &str,
    from: &mpsc::Receiver<T>,
    limit: Duration,
    came: &Came,
) -> Heard<T> {
    let started = Instant::now();
    let mut heard = Heard::Nothing;
    let mut over = |t: Duration| {
        let left = limit.saturating_sub(started.elapsed());
        match from.recv_timeout(left.min(t)) {
            Ok(said) => heard = Heard::Said(said),
            Err(RecvTimeoutError::Disconnected) => {}
            Err(RecvTimeoutError::Timeout) => match came() {
                Some(signal) => heard = Heard::Told(signal),
                None => return left <= t,
            },
        }
        true
    };
    let quick = Wait {
        to,
        wakes: false,
        usually: None,
    };
    let shown = say(x, quick, started, &mut over);
    clear(x, shown);
    heard
}

fn clear(x: &mut Run<'_, '_>, shown: bool) {
    if shown && speaks(x) {
        let _ = write!(x.io.err, "\r\x1b[K");
        let _ = x.io.err.flush();
    }
}

/// Whether a line that is cleared again can be said.
fn speaks(x: &Run<'_, '_>) -> bool {
    x.io.term.stderr && !x.mode.v2 && !x.mode.quiet
}

/// Says the wait once it is worth it, until `over`, which waits for as long as it is told and says whether it is; whether
/// anything was said.
fn say(
    x: &mut Run<'_, '_>,
    wait: Wait<'_>,
    started: Instant,
    over: &mut dyn FnMut(Duration) -> bool,
) -> bool {
    let tty = speaks(x);
    let (after, line, piped) = match wait.wakes {
        true => (
            NOTICEABLE,
            engine::waking_notice(wait.usually, Os::here()),
            "waking containers…".to_owned(),
        ),
        false => (
            LATE,
            engine::late_notice(wait.to),
            format!("waiting for the containers engine {}…", wait.to),
        ),
    };
    let mut shown = false;
    while !over(LOOK) {
        let waited = started.elapsed();
        if !shown && tty && waited >= after {
            let _ = write!(x.io.err, "{}", x.mode.err().cmd(&line));
            let _ = x.io.err.flush();
            shown = true;
        } else if !shown && !tty && !x.mode.quiet && waited >= PIPED_SAY {
            let _ = writeln!(x.io.err, "{piped} ({}s)", waited.as_secs());
            shown = true;
        }
    }
    shown
}
