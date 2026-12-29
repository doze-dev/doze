//! The engine's verbs: `engine start`/`wake` (`engine.wake`), `engine stop` and `sleep` (`engine.stop`, with `exit` for
//! `engine stop`).
//! What stops containers asks first on a terminal and is refused without one (exit 9), naming the flag that
//! proceeds.

use super::Run;
use super::wait::{NOTICEABLE, millis};
use crate::out::{Done, Outcome};
use crate::place::{self, Conn};
use crate::render::engine::Engine;
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{Answer, EngineView, Op, VmPhase};
use doze_containers_view::container;
use doze_containers_view::engine::{self, Did, StopVerb};
use doze_containers_view::format::count;
use doze_containers_view::problem::{self, Problem};
use std::time::Instant;

pub(super) fn engine_of(answer: Answer, op: &str) -> Result<EngineView, Problem> {
    match answer {
        Answer::Engine(v) => Ok(v),
        _ => Err(problem::unexpected(op)),
    }
}

/// `start` / `wake`: the VM up now. A wait a person would notice is said on stderr (with this machine's usual wake
/// time) and cleared when it is over; piped, only past five seconds.
pub(crate) fn wake(x: &mut Run<'_, '_>) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let before = conn.status()?;
    if before.vm == VmPhase::Awake {
        let mut e = Engine::status(before, x.now_ms(), *x.inv);
        e.did = Some(Did::WasAwake);
        return Ok(Done::ok(e));
    }
    let usually = before.wakes_in_ms;
    let (answer, took) = super::wait::said(
        x,
        super::wait::Wait {
            to: "to wake",
            wakes: true,
            usually,
        },
        move || conn.call(Op::EngineWake),
    )?;
    let answer = answer?;
    let mut e = Engine::status(engine_of(answer, "engine.wake")?, x.now_ms(), *x.inv);
    e.did = Some(Did::Woke);
    e.took_ms = (took >= NOTICEABLE).then_some(millis(took));
    Ok(Done::ok(e))
}

/// `stop` (the daemon exits too) and `sleep`: refused while containers are awake unless `--force`, `-y`, or a yes
/// on a terminal; the containers it stops are named.
pub(crate) fn stop(x: &mut Run<'_, '_>, force: bool, verb: StopVerb) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let awake: Vec<String> = conn
        .containers()?
        .into_iter()
        .filter(container::is_awake)
        .map(|c| c.name.clone())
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
    let to = match awake.len() {
        0 => "to stop".to_owned(),
        n => format!("to stop {}", count(n, "container", "containers")),
    };
    let quick = super::wait::Wait {
        to: &to,
        wakes: false,
        usually: None,
    };
    // Each container has its time to end, and they are stopped one after another.
    let stop = || conn.try_call(Op::EngineStop { force, exit });
    let view = match super::wait::said(x, quick, stop)?.0 {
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
