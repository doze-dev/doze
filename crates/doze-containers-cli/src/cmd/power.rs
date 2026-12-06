//! The engine's verbs: `start`/`wake` (`engine.wake`), `stop` and `sleep` (`engine.stop`, with `exit` for `stop`).
//! What stops containers asks first on a terminal and is refused without one (exit 9), naming the flag that
//! proceeds.

use super::Run;
use crate::out::{Done, Outcome};
use crate::place::{Conn, Place};
use crate::render::engine::Engine;
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{Answer, EngineView, Op, VmPhase};
use doze_containers_view::engine::{self, Did, StopVerb};
use doze_containers_view::problem::{self, Problem, codes};
use doze_containers_view::{Os, container};
use std::time::{Duration, Instant};

/// Under this a wait is not worth a line.
const NOTICEABLE: Duration = Duration::from_millis(300);
/// Piped, a wait is said once it passes this.
const PIPED_SAY: Duration = Duration::from_secs(5);

fn engine_of(answer: Answer, op: &str) -> Result<EngineView, Problem> {
    match answer {
        Answer::Engine(v) => Ok(v),
        _ => Err(problem::unexpected(op)),
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// `start` / `wake`: the VM up now. A wait a person would notice is said on stderr (with this machine's usual wake
/// time) and cleared when it is over; piped, only past five seconds.
pub(crate) fn wake(x: &mut Run<'_, '_>) -> Outcome {
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let before = conn.status()?;
    if before.vm == VmPhase::Awake {
        let mut e = Engine::status(before, x.now_ms(), *x.inv);
        e.did = Some(Did::WasAwake);
        return Ok(Done::ok(e));
    }
    let usually = before.wakes_in_ms;
    let started = Instant::now();
    let call = std::thread::spawn(move || conn.call(Op::EngineWake));
    let tty = x.io.term.stderr && !x.mode.v2 && !x.mode.quiet;
    let mut said = false;
    while !call.is_finished() {
        std::thread::sleep(Duration::from_millis(20));
        let waited = started.elapsed();
        if !said && tty && waited >= NOTICEABLE {
            let line = engine::waking_notice(usually, Os::here());
            let _ = write!(x.io.err, "{}", x.mode.err().cmd(&line));
            let _ = x.io.err.flush();
            said = true;
        } else if !said && !tty && !x.mode.quiet && waited >= PIPED_SAY {
            let _ = writeln!(x.io.err, "waking containers… ({}s)", waited.as_secs());
            said = true;
        }
    }
    if said && tty {
        let _ = write!(x.io.err, "\r\x1b[K");
    }
    let took = started.elapsed();
    let answer = call
        .join()
        .map_err(|_| Problem::new(codes::BUG, "the wake's thread failed"))??;
    let mut e = Engine::status(engine_of(answer, "engine.wake")?, x.now_ms(), *x.inv);
    e.did = Some(Did::Woke);
    e.took_ms = (took >= NOTICEABLE).then_some(millis(took));
    Ok(Done::ok(e))
}

/// `stop` (the daemon exits too) and `sleep`: refused while containers are awake unless `--force`, `-y`, or a yes
/// on a terminal; the containers it stops are named.
pub(crate) fn stop(x: &mut Run<'_, '_>, force: bool, verb: StopVerb) -> Outcome {
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let awake: Vec<String> = conn
        .containers()?
        .into_iter()
        .filter(container::is_awake)
        .map(|c| c.name)
        .collect();
    let mut force = force || x.mode.yes;
    if !awake.is_empty() && !force {
        let (lines, question) = engine::stop_ask(verb, &awake);
        match x.confirm(&lines, &question) {
            Some(true) => force = true,
            Some(false) => return Err(Problem::declined("nothing changed")),
            None => return Err(engine::containers_awake(verb, awake.len(), x.inv)),
        }
    }
    let exit = verb == StopVerb::Stop;
    let started = Instant::now();
    let mut unchanged = false;
    let view = match conn.try_call(Op::EngineStop { force, exit }) {
        Ok(a) => engine_of(a, "engine.stop")?,
        Err(f) if f.code == ErrorCode::Unchanged => {
            unchanged = true;
            conn.status()?
        }
        Err(f) if f.code == ErrorCode::Conflict && !force => {
            return Err(engine::stop_refused(verb, &f.message, x.inv));
        }
        Err(f) => return Err(problem::fault(&f)),
    };
    let mut e = Engine::status(view, x.now_ms(), *x.inv);
    e.did = Some(match (unchanged, verb) {
        (true, _) => Did::WasAsleep,
        (false, StopVerb::Stop) => Did::Stopped,
        (false, StopVerb::Sleep) => Did::Slept,
    });
    // A time only where it was worth waiting for.
    e.took_ms = Some(started.elapsed())
        .filter(|d| *d >= NOTICEABLE)
        .map(millis);
    if force {
        e.stopped = awake;
    }
    Ok(Done::ok(e))
}
