//! Unary answers, as Go's `Server.unary` dispatches them to a fakedaemon: the scripted status, verbs that change it as
//! the daemon would (and tell subscribers), log reads with run, tail and since, and data actions.

use super::State;
use super::script::Fail;
use crate::client::connection::lock;
use crate::{Frame, InstanceView, LogFrame, Op, Request, Response, Topic};

/// The answer to one unary request.
pub(crate) fn answer(state: &State, req: &Request) -> Response {
    let Some(op) = req.known_op() else {
        return unknown(req);
    };
    if let Some(r) = canned(state, req, op) {
        return r;
    }
    match op {
        Op::Status | Op::Reach => Response {
            ok: true,
            ..lock(&state.script).status.clone()
        },
        Op::Logs => logs(state, req),
        // The Rust daemon's op: the scripted change list, the target's alone when one is named.
        Op::Plan => {
            let s = lock(&state.script);
            outcome(
                s.failure("plan", &req.db),
                Response {
                    changes: s
                        .plan
                        .iter()
                        .filter(|c| req.db.is_empty() || c.instance == req.db)
                        .cloned()
                        .collect(),
                    differs: s.differs.clone(),
                    ..Response::default()
                },
            )
        }
        Op::Outputs => outputs(state),
        Op::Admin => {
            pause(state);
            let s = lock(&state.script);
            outcome(
                s.failure("admin", &req.action),
                Response {
                    result: s.admin_result.clone(),
                    ..Response::default()
                },
            )
        }
        // A block the script has no answer for: as the daemon says of a module without it.
        Op::Value | Op::Children => Response {
            error: format!(
                "instance {:?} has no answer for that in this fixture",
                req.db
            ),
            ..Response::default()
        },
        // Unscripted: as a daemon from before the op.
        Op::ResetPlan
        | Op::Data
        | Op::Judge
        | Op::Hold
        | Op::Holding
        | Op::Release
        | Op::Restored => unknown(req),
        // Said of a block whose start the script lets fail: from here on it does not.
        Op::AsItIs => {
            starts(state, &req.db);
            Response {
                ok: true,
                ..Response::default()
            }
        }
        _ => {
            pause(state);
            let fail = lock(&state.script).failure(&req.op, &req.db).cloned();
            if fail.is_none() {
                change(state, op, &req.db);
            }
            outcome(fail.as_ref(), Response::default())
        }
    }
}

/// No start of `name` fails any more.
fn starts(state: &State, name: &str) {
    let key = format!("up {name}");
    lock(&state.script).fail.retain(|f| f.key != key);
}

fn unknown(req: &Request) -> Response {
    Response {
        error: format!("unknown op: {}", req.op),
        ..Response::default()
    }
}

/// The Rust daemon's `outputs` op: the scripted status says what the outputs are.
fn outputs(state: &State) -> Response {
    Response {
        ok: true,
        outputs: lock(&state.script).status.outputs.clone(),
        ..Response::default()
    }
}

/// A canned answer to a block request (or a form) wins: a value, a page of a tree, a form's field error.
fn canned(state: &State, req: &Request, op: Op) -> Option<Response> {
    if !matches!(
        op,
        Op::Value
            | Op::Children
            | Op::Admin
            | Op::ResetPlan
            | Op::Reset
            | Op::Remove
            | Op::ShareJoin
            | Op::ShareReady
            | Op::Data
            | Op::Holding
            | Op::Judge
    ) {
        return None;
    }
    let r = lock(&state.script)
        .answer(req)
        .map(|a| a.response.clone())?;
    if op == Op::Admin {
        pause(state);
    }
    if op == Op::Reset {
        starts(state, &req.db);
    }
    Some(Response {
        ok: r.error.is_empty(),
        ..r
    })
}

/// Waits as long as the script says a verb takes.
fn pause(state: &State) {
    let d = lock(&state.script).verb_delay;
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

fn outcome(fail: Option<&Fail>, ok: Response) -> Response {
    match fail {
        Some(f) => Response {
            error: f.error.clone(),
            code: f.code.clone(),
            ..Response::default()
        },
        None => Response { ok: true, ..ok },
    }
}

/// Changes the status the way a verb would, and tells held subscribers with a snapshot.
fn change(state: &State, op: Op, target: &str) {
    let instances = {
        let mut s = lock(&state.script);
        if op == Op::Remove {
            s.status.instances.retain(|i| i.name != target);
        }
        let mine = s.status.instances.iter_mut().filter(|i| i.name == target);
        let apply: fn(&mut InstanceView) = match op {
            Op::Pin | Op::KeepAwake => |i| i.keep_awake = !i.keep_awake,
            Op::Sleep | Op::Down => |i| {
                if !i.disabled {
                    (i.state, i.ram, i.cpu, i.conns) = ("reaped".into(), 0, 0.0, 0);
                    i.holders.retain(|h| h.kind != "connection");
                }
            },
            Op::Wake | Op::Boot => |i| {
                if !i.disabled {
                    i.state = "active".into();
                }
            },
            Op::Off => |i| {
                i.disabled = true;
                (i.state, i.ram, i.cpu, i.conns) = ("reaped".into(), 0, 0.0, 0);
            },
            Op::On => |i| {
                i.disabled = false;
                i.state = "reaped".into();
            },
            Op::Remove => |_| {},
            _ => return,
        };
        mine.for_each(apply);
        s.status.instances.clone()
    };
    tell(state, instances);
}

/// Tells held subscribers what the instances are now, whole.
fn tell(state: &State, instances: Vec<InstanceView>) {
    state.push(&Frame {
        topic: Topic::Instances.as_str().into(),
        snapshot: true,
        instances,
        ..Frame::default()
    });
}

/// The lines an instance printed: run 0 is every line, another run only its own; then since, then tail.
fn logs(state: &State, req: &Request) -> Response {
    let s = lock(&state.script);
    let declared = s.status.instances.iter().any(|i| i.name == req.db)
        || s.logs.iter().any(|l| l.instance == req.db);
    if !declared {
        return Response {
            error: format!("instance {:?} is not declared", req.db),
            ..Response::default()
        };
    }
    let since = req
        .since_time
        .unix_nanos()
        .filter(|_| !req.since_time.is_zero());
    let mut log: Vec<LogFrame> = s
        .logs
        .iter()
        .filter(|l| l.instance == req.db)
        .filter(|l| req.run <= 0 || l.run == req.run)
        .filter(|l| since.is_none_or(|t| l.time.unix_nanos().is_some_and(|lt| lt >= t)))
        .cloned()
        .collect();
    if let Ok(tail) = usize::try_from(req.tail)
        && tail > 0
        && log.len() > tail
    {
        log.drain(..log.len() - tail);
    }
    let lines = log.iter().map(|l| l.line.clone()).collect();
    Response {
        ok: true,
        lines,
        log,
        ..Response::default()
    }
}
