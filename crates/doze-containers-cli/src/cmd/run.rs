//! `run [flags] IMAGE [COMMAND…]`: a container made from the image (pulled first when it is not here) and started,
//! waking the engine when it sleeps, said as every wake is. Attached, its output is carried until it ends and the
//! run exits with the container's code (Ctrl-C is passed on to it; with `-t` keys go to it as typed, and ctrl-p
//! ctrl-q leaves it running). With `-d` it is started and named, and the run ends.

use super::Run;
use super::carry::{self, How, Tick};
use super::stream::{exited, not_started};
use super::verbs::{find, pull_image};
use super::wait::{self, NOTICEABLE, millis};
use crate::args::RunArgs;
use crate::out::{Done, Outcome};
use crate::place::{Conn, Place};
use crate::render::verbs::{Acted, Verbed};
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{
    Answer, ContainerPhase, ContainerView, Create, EventKind, Op, Sleep, VmPhase,
};
use doze_containers_view::Invocation;
use doze_containers_view::card;
use doze_containers_view::problem;
use doze_containers_view::problem::Problem;
use doze_containers_view::verbs::{self, Did};
use std::time::{Duration, Instant};

/// How long a run with a terminal looks for its container to end after its output did, before it is taken as
/// left running (ctrl-p ctrl-q).
const DETACHED: Duration = Duration::from_secs(1);

fn create(x: &mut Run<'_, '_>, conn: &mut Conn, a: &RunArgs) -> Result<ContainerView, Problem> {
    let var = |n: &str| x.io.var(n);
    let request = super::request::request(a, &var)?;
    let make = || {
        Op::ContainerCreate(Box::new(Create {
            name: a.name.clone(),
            image: a.image.clone(),
            request: request.clone(),
            sleep: Sleep::Default,
            stack: None,
            auto_remove: a.rm,
        }))
    };
    let made = match conn.try_call(make()) {
        Err(f) if f.code == ErrorCode::NotFound => {
            if !x.mode.quiet && !x.mode.v2 {
                let line = verbs::pulling_first(&a.image);
                let _ = write!(x.io.err, "{}", x.mode.err().block(&[line]));
            }
            pull_image(x, conn, &a.image)?;
            conn.try_call(make())
        }
        other => other,
    };
    match made.map_err(|f| problem::fault(&f))? {
        Answer::Container(c) => Ok(*c),
        _ => Err(problem::unexpected("container.create")),
    }
}

/// Starts `id`, saying the wait; the container as it started, and how long that took when it was worth saying.
fn start(
    x: &mut Run<'_, '_>,
    place: &Place,
    id: &str,
    vm: VmPhase,
    usually: Option<u64>,
) -> Result<(ContainerView, Option<u64>), Problem> {
    let mut conn = Conn::open(x, place)?;
    let op = Op::ContainerStart {
        container: id.to_owned(),
    };
    let wakes = vm != VmPhase::Awake;
    let (answer, took) = wait::said(x, wakes, usually, move || conn.try_call(op))?;
    let view = match answer {
        Ok(Answer::Container(c)) => *c,
        Ok(_) => return Err(problem::unexpected("container.start")),
        Err(f) => return Err(not_started(&f.message, f.exit_code.unwrap_or(125))),
    };
    Ok((view, (wakes && took >= NOTICEABLE).then_some(millis(took))))
}

/// A start refused for a port already taken, in words that say which and what to do: the engine's own are
/// Docker's, which name an endpoint and no way out. The container `run` made is still there unless `--rm`.
fn said(p: Problem, name: &str, removed: bool, inv: &Invocation) -> Problem {
    let Some(at) = taken_port(&p.message) else {
        return p;
    };
    let mut out = Problem::new(p.code, format!("{at} is taken already"));
    if removed {
        return out.fix("run it again with another -p (HOST:CONTAINER)");
    }
    out = out.note(format!("{name} was made and has not started"));
    out.fix(inv.cmd(&format!("rm {name}   (then run it with another -p)")))
}

/// The address a refused start could not have, in either of the engine's wordings of Docker's.
fn taken_port(message: &str) -> Option<&str> {
    let after = |start: &str, end: &str| {
        let (_, rest) = message.split_once(start)?;
        Some(rest.split_once(end)?.0)
    };
    after("Bind for ", " failed: port is already allocated")
        .or_else(|| after("failed to bind host port ", "/tcp: address already in use"))
        .or_else(|| after("failed to bind host port ", "/udp: address already in use"))
}

/// `run`.
pub(crate) fn run(x: &mut Run<'_, '_>, a: &RunArgs) -> Outcome {
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let engine = conn.status()?;
    let made = create(x, &mut conn, a)?;
    if a.detach {
        let (view, took_ms) = start(x, &place, &made.id, engine.vm, engine.wakes_in_ms)
            .map_err(|p| said(p, &made.name, false, x.inv))?;
        let fronted = super::open::front_door_held(x);
        // At a terminal, a card says how to reach it; anywhere else, one line says what to type next.
        let notes = x
            .mode
            .columns
            .filter(|_| x.mode.color_err)
            .and_then(|width| card::ran_card(&view, fronted, x.inv, width))
            .unwrap_or_else(|| vec![verbs::ran_detached(&view, x.inv)]);
        return Ok(Done::ok(Verbed {
            acted: vec![Acted {
                view,
                did: Did::Started,
                took_ms,
            }],
            notes,
            fronted,
            refused: Vec::new(),
        }));
    }
    let attach = Op::ContainerAttach {
        container: made.id.clone(),
    };
    let ticket = match conn.call(attach)? {
        Answer::Stream(t) => t,
        _ => return Err(problem::unexpected("container.attach")),
    };
    let stream = conn
        .0
        .open(&ticket)
        .map_err(|e| verbs::stream_failed(&e.to_string()))?;
    if let Err(p) = start(x, &place, &made.id, engine.vm, engine.wakes_in_ms) {
        if a.rm {
            let _ = conn.try_call(Op::ContainerRemove {
                container: made.id.clone(),
                force: true,
                volumes: true,
            });
        }
        return Err(said(p, &made.name, a.rm, x.inv));
    }
    let how = How {
        tty: a.tty,
        stdin: a.interactive,
    };
    let id = made.id.clone();
    carry::carry(x, stream, how, true, &mut |tick| {
        let op = match tick {
            // Docker's sig-proxy: Ctrl-C is the container's to act on; a second ends this run.
            Tick::Interrupted => Op::ContainerSignal {
                container: id.clone(),
                signal: "SIGINT".into(),
            },
            Tick::Resized(cols, rows) => Op::StreamResize {
                stream: doze_containers_client::StreamTicket(id.clone()),
                cols,
                rows,
            },
        };
        let _ = conn.try_call(op);
        true
    });
    ended(x, &place, &made, a.tty)
}

/// How the run ends once the container's output has: its exit code; or, with a terminal, left running.
fn ended(x: &mut Run<'_, '_>, place: &Place, made: &ContainerView, tty: bool) -> Outcome {
    let mut conn = Conn::open(x, place)?;
    let since = Instant::now();
    loop {
        match find(&mut conn, &made.id, x.inv) {
            Ok(c) if c.phase == ContainerPhase::Exited => {
                return Ok(exited(c.exit_code.unwrap_or(0)));
            }
            Ok(_) if tty && since.elapsed() < DETACHED => {
                std::thread::sleep(Duration::from_millis(50))
            }
            Ok(c) if tty => {
                let line = verbs::ran_detached(&c, x.inv);
                let _ = write!(x.io.err, "{}", x.mode.err().block(&[line]));
                return Ok(exited(0));
            }
            // Removed already (--rm), or still ending: the engine's events say how it ended.
            Ok(_) | Err(_) => break,
        }
    }
    let mut code = None;
    let id = made.id.clone();
    conn.events(Some(0), |e| match e.kind {
        EventKind::Container(c) if c.id == id && c.phase == ContainerPhase::Exited => {
            code = c.exit_code;
            false
        }
        EventKind::ContainerRemoved { id: gone } if gone == id => false,
        _ => true,
    })?;
    Ok(exited(code.unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_port_is_read_from_either_wording() {
        let engine = "failed to set up container networking: driver failed programming external connectivity \
                      on endpoint web (14ef): failed to bind host port 127.0.0.1:38092/tcp: address already in use";
        assert_eq!(taken_port(engine), Some("127.0.0.1:38092"));
        let other = "Bind for 0.0.0.0:80 failed: port is already allocated";
        assert_eq!(taken_port(other), Some("0.0.0.0:80"));
        assert_eq!(taken_port("no such image"), None);
    }
}
