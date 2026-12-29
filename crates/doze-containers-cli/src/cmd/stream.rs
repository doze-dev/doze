//! The verbs that carry a container's bytes: `logs NAME` (its kept output; never wakes it) and `exec NAME CMD…` (a
//! command in it; a sleeping container is woken, said as every wake is), with how a process ended read from the
//! engine's events.

use super::Run;
use super::carry::{self, How, Next, Over, READER_GONE, Tick};
use super::verbs::find;
use crate::args::{ExecArgs, Logs};
use crate::out::{Done, Outcome, View};
use crate::place::{self, Conn, Place};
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
        view: View::Exited(code_of(code)),
        problem: None,
    }
}

fn code_of(code: i32) -> u8 {
    u8::try_from(code.clamp(0, 255)).unwrap_or(255)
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
    let place = place::of(x.io);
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
        reads: true,
    };
    // Ctrl-C ends a follow, its last line written.
    let carried = carry::carry(x, stream, how, l.follow, &mut |tick| match tick {
        Tick::Interrupted => Next::Leave,
        _ => Next::Go,
    });
    Ok(exited(match carried.over {
        Over::ReaderGone => i32::from(READER_GONE),
        Over::Ended | Over::Left => 0,
    }))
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
    typed_into(x, (e.interactive, e.tty), "exec")?;
    let place = place::of(x.io);
    let var = |n: &str| x.io.var(n);
    let mut env = super::request::env(&e.env, &var);
    env.extend(terminal_of(x, e.tty, &env));
    let opened = begin(x, &place, &e.container, |container| Exec {
        container,
        argv: e.command.clone(),
        env,
        user: e.user.clone(),
        working_dir: e.workdir.clone(),
        tty: e.tty,
    })?;
    let how = How {
        tty: e.tty,
        stdin: e.interactive,
        reads: false,
    };
    let code = carry_to_end(x, &place, opened, how)?;
    Ok(exited(i32::from(code)))
}

/// Whether `-it` can be done here: with `-t` the input is a person's keys, so it is a terminal or none.
pub(super) fn typed_into(
    x: &Run<'_, '_>,
    (interactive, tty): (bool, bool),
    verb: &str,
) -> Result<(), Problem> {
    match interactive && tty && !x.io.term.stdin {
        true => Err(verbs::no_terminal(verb)),
        false => Ok(()),
    }
}

/// What a command with a terminal is told of this one, unless `env` says it.
pub(super) fn terminal_of(x: &Run<'_, '_>, tty: bool, env: &[String]) -> Option<String> {
    let told = env.iter().any(|v| v.starts_with("TERM="));
    let term = x.io.var("TERM").filter(|_| tty && !told)?;
    Some(format!("TERM={term}"))
}

/// The command `make` says, given the id of the container that is `asked` for: made, and the container woken for it,
/// which is said as every wake is. What its stream is opened with.
pub(super) fn begin(
    x: &mut Run<'_, '_>,
    place: &Place,
    asked: &str,
    make: impl FnOnce(String) -> Exec,
) -> Result<(Conn, StreamTicket), Problem> {
    let mut conn = Conn::open(x, place)?;
    let c = find(&mut conn, asked, x.inv)?;
    let engine = conn.status()?;
    let id = c.id.clone();
    let op = Op::ContainerExec(Box::new(make(id.clone())));
    let wakes = c.phase == ContainerPhase::Asleep || engine.vm != VmPhase::Awake;
    let (answer, _) = super::wait::said(x, wakes, engine.wakes_in_ms, move || {
        let a = conn.try_call(op);
        (conn, a)
    })?;
    let (mut conn, answer) = answer;
    match answer {
        Ok(a) => Ok((conn, ticket(a, "container.exec")?)),
        Err(f) => Err(super::verbs::needs_running(&mut conn, (&f, &id), x.inv)),
    }
}

/// Runs a command that was made ([`begin`]) to its end, its bytes carried and this terminal's size followed: the code it
/// ended with.
pub(super) fn carry_to_end(
    x: &mut Run<'_, '_>,
    place: &Place,
    (mut conn, t): (Conn, StreamTicket),
    how: How,
) -> Result<u8, Problem> {
    let stream = conn
        .0
        .open(&t)
        .map_err(|err| verbs::stream_failed(&err.to_string()))?;
    let resize = t.clone();
    let carried = carry::carry(x, stream, how, false, &mut |tick| {
        if let Tick::Resized(cols, rows) = tick {
            let op = Op::StreamResize {
                stream: resize.clone(),
                cols,
                rows,
            };
            let _ = conn.try_call(op);
        }
        Next::Go
    });
    if carried.over == Over::ReaderGone {
        return Ok(READER_GONE);
    }
    let not_run = String::from_utf8_lossy(&carried.first);
    Ok(match exec_code(place, x, t) {
        Some(code) => code_of(code),
        None if shell::is_missing(&not_run) => 127,
        None => 126,
    })
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
