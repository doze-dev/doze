//! A call that may wake the engine (`engine start`, `start`, `run`, `exec`), made on a thread of its own while this
//! one says the wait as every wake is said: on a terminal once it is worth noticing (with this machine's usual wake
//! time), cleared when it is over; piped, only past five seconds.

use super::Run;
use doze_containers_view::Os;
use doze_containers_view::engine;
use doze_containers_view::problem::{Problem, codes};
use std::time::{Duration, Instant};

/// Under this a wait is not worth a line.
pub(crate) const NOTICEABLE: Duration = Duration::from_millis(300);
/// Piped, a wait is said once it passes this.
const PIPED_SAY: Duration = Duration::from_secs(5);

/// Milliseconds, for a document.
pub(crate) fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Runs `call`, saying the wait while it lasts when `wakes` (the VM, or the container, is asleep); `usually` is the
/// engine's usual wake. Gives back what it answered and how long it took.
pub(crate) fn said<R: Send + 'static>(
    x: &mut Run<'_, '_>,
    wakes: bool,
    usually: Option<u64>,
    call: impl FnOnce() -> R + Send + 'static,
) -> Result<(R, Duration), Problem> {
    let started = Instant::now();
    let call = std::thread::spawn(call);
    let tty = x.io.term.stderr && !x.mode.v2 && !x.mode.quiet;
    let mut shown = false;
    while wakes && !call.is_finished() {
        std::thread::sleep(Duration::from_millis(20));
        let waited = started.elapsed();
        if !shown && tty && waited >= NOTICEABLE {
            let line = engine::waking_notice(usually, Os::here());
            let _ = write!(x.io.err, "{}", x.mode.err().cmd(&line));
            let _ = x.io.err.flush();
            shown = true;
        } else if !shown && !tty && !x.mode.quiet && waited >= PIPED_SAY {
            let _ = writeln!(x.io.err, "waking containers… ({}s)", waited.as_secs());
            shown = true;
        }
    }
    let answer = call
        .join()
        .map_err(|_| Problem::new(codes::BUG, "the wake's thread failed"))?;
    if shown && tty {
        let _ = write!(x.io.err, "\r\x1b[K");
    }
    Ok((answer, started.elapsed()))
}
