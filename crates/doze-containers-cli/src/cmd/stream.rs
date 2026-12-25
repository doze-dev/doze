//! The verbs that carry a container's bytes: `logs NAME` (its kept output; never wakes it) and `exec NAME CMD…` (a
//! command in it; a sleeping container is woken, said as every wake is), with how a process ended read from the
//! engine's events.

use super::Run;
use super::carry::{self, How, Tick};
use super::verbs::find;
use crate::args::{ExecArgs, Logs};
use crate::out::{Done, Outcome, View};
use crate::place::{Conn, Place};
use doze_containers_client::StreamTicket;
use doze_containers_client::control::{Answer, ContainerPhase, EventKind, Exec, Op, VmPhase};
use doze_containers_view::problem::{self, Code, Problem, codes};
use doze_containers_view::{shell, verbs};
use std::sync::mpsc;
use std::time::Duration;

/// How long `exec` waits, after its output ends, to hear how the command ended.
const EXIT_WAIT: Duration = Duration::from_secs(10);

/// What an ended stream leaves: the process's own code.
pub(crate) fn exited(code: i32) -> Done {
    Done {
        view: View::Exited(u8::try_from(code.clamp(0, 255)).unwrap_or(255)),
        problem: None,
    }
}

/// A process that could not start, with the code Docker gives it (125, 126 or 127).
pub(crate) fn not_started(message: &str, exit: u8) -> Problem {
    Problem::new(
        Code::of(codes::ENGINE_REFUSED.id, exit, codes::ENGINE_REFUSED.kind),
        message.trim(),
    )
}

fn ticket(a: Answer, op: &str) -> Result<StreamTicket, Problem> {
    match a {
        Answer::Stream(t) => Ok(t),
        _ => Err(problem::unexpected(op)),
    }
}

/// `logs [-f] [-n N] [-t] NAME`; with no name, the engine's own log is `engine logs`.
pub(crate) fn logs(x: &mut Run<'_, '_>, l: &Logs) -> Outcome {
    let Some(name) = &l.container else {
        let mut rest = String::new();
        if l.follow {
            rest.push_str(" -f");
        }
        if let Some(n) = l.tail {
            rest.push_str(&format!(" -n {n}"));
        }
        return Err(verbs::engine_verb("logs", &rest, x.inv));
    };
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let c = find(&mut conn, name, x.inv)?;
    let op = Op::ContainerLogs {
        container: c.id.clone(),
        follow: l.follow,
        tail: l.tail.map(|n| n as u64),
        timestamps: l.timestamps,
    };
    let t = ticket(conn.call(op)?, "container.logs")?;
    let stream = conn
        .0
        .open(&t)
        .map_err(|e| verbs::stream_failed(&e.to_string()))?;
    let how = How {
        tty: c.request.tty,
        stdin: false,
    };
    // Ctrl-C ends a follow, its last line written.
    carry::carry(x, stream, how, l.follow, &mut |_| false);
    Ok(exited(0))
}

/// The code `ticket`'s command ended with, from the engine's events (those it still holds, then what comes).
fn exec_code(place: &Place, x: &Run<'_, '_>, ticket: StreamTicket) -> Option<i32> {
    let mut conn = Conn::open(x, place).ok()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = conn.events(Some(0), |e| match e.kind {
            EventKind::ExecExited {
                stream, exit_code, ..
            } if stream == ticket => {
                let _ = tx.send(exit_code);
                false
            }
            _ => true,
        });
    });
    rx.recv_timeout(EXIT_WAIT).ok()
}

/// `exec [-it] NAME CMD…`: exits with the command's code.
pub(crate) fn exec(x: &mut Run<'_, '_>, e: &ExecArgs) -> Outcome {
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let c = find(&mut conn, &e.container, x.inv)?;
    let engine = conn.status()?;
    let var = |n: &str| x.io.var(n);
    let mut env = super::request::env(&e.env, &var);
    if e.tty
        && !env.iter().any(|v| v.starts_with("TERM="))
        && let Some(term) = x.io.var("TERM")
    {
        env.push(format!("TERM={term}"));
    }
    let op = Op::ContainerExec(Box::new(Exec {
        container: c.id.clone(),
        argv: e.command.clone(),
        env,
        user: e.user.clone(),
        working_dir: e.workdir.clone(),
        tty: e.tty,
    }));
    let wakes = c.phase == ContainerPhase::Asleep || engine.vm != VmPhase::Awake;
    let (answer, _) = super::wait::said(x, wakes, engine.wakes_in_ms, move || {
        let a = conn.try_call(op);
        (conn, a)
    })?;
    let (mut conn, answer) = answer;
    let t = match answer {
        Ok(a) => ticket(a, "container.exec")?,
        Err(f) => return Err(super::verbs::refused(&f, &e.container, x.inv)),
    };
    let stream = conn
        .0
        .open(&t)
        .map_err(|err| verbs::stream_failed(&err.to_string()))?;
    let how = How {
        tty: e.tty,
        stdin: e.interactive,
    };
    let resize = t.clone();
    let first = carry::carry(x, stream, how, false, &mut |tick| {
        if let Tick::Resized(cols, rows) = tick {
            let op = Op::StreamResize {
                stream: resize.clone(),
                cols,
                rows,
            };
            let _ = conn.try_call(op);
        }
        true
    });
    match exec_code(&place, x, t) {
        Some(code) => Ok(exited(code)),
        None if shell::is_missing(&String::from_utf8_lossy(&first)) => Ok(exited(127)),
        None => Ok(exited(126)),
    }
}
