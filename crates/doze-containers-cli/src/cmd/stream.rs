//! The verbs that carry a container's bytes: `logs NAME` (its kept output; never wakes it) and `exec NAME CMD…` (a
//! command in it; a sleeping container is woken, said as every wake is), with how a process ended read from the
//! engine's events.

use super::Run;
use super::carry::{self, Came, Cut, How, Next, Over, READER_GONE, Tick};
use super::since::Since;
use super::verbs::find;
use super::wait::{self, Heard};
use super::way_out::Answers;
use crate::args::{ExecArgs, Logs, Tail};
use crate::out::{Done, Outcome, View};
use crate::place::{self, Conn, Place};
use doze_containers_client::control::{Answer, ContainerPhase, EventKind, Exec, Op, VmPhase};
use doze_containers_client::{Client, StreamTicket};
use doze_containers_view::problem::{self, Code, Problem, codes};
use doze_containers_view::{shell, verbs};
use std::sync::mpsc;
use std::time::Duration;

/// How long `exec` waits, after its output ends, to hear how the command ended.
const EXIT_WAIT: Duration = Duration::from_secs(10);

/// The same once the engine said that the command did not start: only a program that writes those very words is heard.
const REFUSED_WAIT: Duration = Duration::from_millis(200);

/// The exit code of a program that was not run, or whose end the engine did not say.
pub(super) const CANNOT_RUN: u8 = 126;

/// What an ended stream leaves: the process's own code.
pub(crate) fn exited(code: i32) -> Done {
    Done {
        view: View::Exited(code_of(code)),
        problem: None,
    }
}

pub(super) fn code_of(code: i32) -> u8 {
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
        if let Some(Tail::Last(n)) = l.tail {
            rest.push_str(&format!(" -n {n}"));
        }
        return Err(verbs::engine_verb("logs", &rest, x.inv));
    };
    let since = since(x, l)?;
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let c = find(&mut conn, name, x.inv)?;
    let op = Op::ContainerLogs {
        container: c.id.clone(),
        follow: l.follow,
        tail: match l.tail {
            Some(Tail::Last(n)) => Some(n),
            Some(Tail::All) | None => None,
        },
        timestamps: l.timestamps || since.is_some(),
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
        answers: None,
        since,
    };
    // Ctrl-C ends a follow, its last line written.
    let carried = carry::carry(x, stream, how, l.follow, &mut |tick| match tick {
        Tick::Told(_) => Next::Leave,
        _ => Next::Go,
    });
    let code = match carried.over {
        Over::ReaderGone => READER_GONE,
        Over::Unwritten => carried
            .cut
            .map_or(Ok(0), |cut| Err(cut_off(&c.name, cut)))?,
        Over::Told(signal) => signal.exit(),
        Over::Left | Over::Unanswered => 0,
        Over::Ended => {
            // An engine that goes closes the stream as one that has said all of it does.
            let still = Op::ContainerInspect {
                container: c.id.clone(),
            };
            let gone = conn.call_within(still, ANSWERS_AFTER).is_none();
            let why = || Cut::Output("the containers engine went away".to_owned());
            if let Some(cut) = carried.cut.or_else(|| gone.then(why)) {
                return Err(cut_off(&c.name, cut));
            }
            0
        }
    };
    match carried.missing && code == 0 {
        true => Err(verbs::output_missing(&c.name)),
        false => Ok(exited(i32::from(code))),
    }
}

/// How long an engine has to answer once a log has ended.
const ANSWERS_AFTER: Duration = Duration::from_secs(10);

fn cut_off(name: &str, cut: Cut) -> Problem {
    match cut {
        Cut::Output(why) => verbs::output_cut(name, &why),
        Cut::Broke(why) => verbs::broken_off(name, &why),
        Cut::Input(why) => verbs::input_cut(name, &why),
    }
}

/// What a program's `code` is told as, 0 only when all of its output and input came through: that is said otherwise.
pub(super) fn whole(name: &str, code: u8, cut: Option<Cut>) -> Result<u8, Problem> {
    let Some(cut) = cut else {
        return Ok(code);
    };
    // 255 is the engine's own code for a command whose stream broke. A 0 may have been told before that: what broke off is
    // believed over it, as over nothing else.
    let engines = matches!(cut, Cut::Broke(_)) && code == 255;
    let p = cut_off(name, cut);
    let exit = match code {
        0 => CANNOT_RUN,
        _ if engines => CANNOT_RUN,
        code => code,
    };
    Err(Problem {
        code: Code::of(p.code.id, exit, p.code.kind),
        ..p
    })
}

/// The moment `--since` names.
fn since(x: &Run<'_, '_>, l: &Logs) -> Result<Option<Since>, Problem> {
    let Some(said) = &l.since else {
        return Ok(None);
    };
    let (now, zone) = (x.now_ms(), x.io.host.utc_offset().unwrap_or(0));
    let from = super::since::moment(said, now, zone)
        .ok_or_else(|| verbs::not_a_time(said, &super::since::example(now)))?;
    Ok(Some(Since::new(from, l.timestamps)))
}

/// The code `ticket`'s command ended with, from the engine's events (those it still holds, then what comes).
fn exec_code(
    x: &mut Run<'_, '_>,
    place: &Place,
    ticket: StreamTicket,
    limit: Duration,
    came: &Came,
) -> Option<i32> {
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
    match wait::heard(x, "to say how the command ended", &rx, limit, came) {
        Heard::Said(code) => Some(code),
        Heard::Told(signal) => Some(i32::from(signal.exit())),
        Heard::Nothing => None,
    }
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
        answers: Some(answers(x, &place, opened.1.clone())),
        since: None,
    };
    let code = carry_to_end(x, &place, (opened, &e.container), how)?;
    Ok(exited(i32::from(code)))
}

/// How long an engine has to answer for a session with a terminal.
const ANSWERS_IN: Duration = Duration::from_secs(3);

/// Whether the engine answers for `session`, asked as this terminal's size is told ([`super::way_out`]).
pub(super) fn answers(x: &Run<'_, '_>, place: &Place, session: StreamTicket) -> Answers {
    let (socket, version) = (place.socket(), x.io.version.to_owned());
    std::sync::Arc::new(move |size| {
        let Ok(mut client) = Client::connect_within(&socket, "cli", &version, ANSWERS_IN) else {
            return false;
        };
        let Some((cols, rows)) = size else {
            return true;
        };
        let _ = client.call(Op::StreamResize {
            stream: session.clone(),
            cols,
            rows,
        });
        !client.is_lost()
    })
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
    let to = format!("to run a command in {}", c.name);
    let (answer, _) = wait::said(
        x,
        wait::Wait {
            to: &to,
            wakes,
            usually: engine.wakes_in_ms,
        },
        move || {
            let a = conn.try_call(op);
            (conn, a)
        },
    )?;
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
    ((mut conn, t), name): ((Conn, StreamTicket), &str),
    how: How,
) -> Result<u8, Problem> {
    let stream = conn
        .0
        .open(&t)
        .map_err(|err| verbs::stream_failed(&err.to_string()))?;
    let (resize, tty) = (t.clone(), how.tty);
    let carried = carry::carry(x, stream, how, false, &mut |tick| {
        if let Tick::Resized(cols, rows) = tick {
            let op = Op::StreamResize {
                stream: resize.clone(),
                cols,
                rows,
            };
            conn.tell(op);
        }
        Next::Go
    });
    match carried.over {
        Over::ReaderGone => return Ok(READER_GONE),
        Over::Unwritten => return whole(name, 0, carried.cut),
        Over::Told(signal) => return Ok(signal.exit()),
        Over::Unanswered => return Err(verbs::no_answer_left(name, x.inv)),
        Over::Ended | Over::Left => {}
    }
    let not_run = String::from_utf8_lossy(&carried.first);
    // The engine says why a program did not start in place of its output, and then nothing of how it ended.
    let no_frame = carried.first.get(1..4) != Some(&[0, 0, 0]);
    let refused =
        shell::not_started(&not_run) || (!tty && no_frame && carried.first.first() > Some(&2));
    let limit = if refused { REFUSED_WAIT } else { EXIT_WAIT };
    let came = carried
        .came
        .unwrap_or_else(|| crate::ctrl_c_alone(x.io.host.interrupt()));
    Ok(match exec_code(x, place, t, limit, &came) {
        Some(code) => whole(name, code_of(code), carried.cut)?,
        None if shell::is_missing(&not_run) => 127,
        None if carried.cut.is_some() => whole(name, 0, carried.cut)?,
        None if !refused => {
            let p = verbs::no_reason(name, x.inv);
            return Err(Problem {
                code: Code::of(p.code.id, CANNOT_RUN, p.code.kind),
                ..p
            });
        }
        None => CANNOT_RUN,
    })
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
