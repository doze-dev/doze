//! `run [flags] IMAGE [COMMAND…]`: a container made from the image (pulled first when it is not here) and started,
//! waking the engine when it sleeps, said as every wake is. Attached, its output is carried until it ends and the
//! run exits with the container's code (Ctrl-C is passed on to it; with `-t` keys go to it as typed, and ctrl-p
//! ctrl-q leaves it running). With `-d` it is started and named, and the run ends.

use super::Run;
use super::carry::{self, Carried, How, Next, Over, READER_GONE, Tick};
use super::ending::{self, End, Listening, Meanwhile};
use super::stream::{code_of, exited, not_started, whole};
use super::verbs::{find, pull_image};
use super::wait::{self, NOTICEABLE, millis};
use crate::Signal;
use crate::args::RunArgs;
use crate::out::{Done, Outcome, Render, short_id};
use crate::paint::Paint;
use crate::place::{self, Conn, Place};
use crate::render::verbs::{Acted, Verbed};
use doze_containers_client::control::{
    Answer, ContainerPhase, Create, EngineView, Op, Sleep, VmPhase,
};
use doze_containers_client::{ErrorCode, StreamTicket};
use doze_containers_view::Container;
use doze_containers_view::card;
use doze_containers_view::container;
use doze_containers_view::format::took;
use doze_containers_view::problem;
use doze_containers_view::problem::{Code, Problem, codes};
use doze_containers_view::shared_folders;
use doze_containers_view::verbs::{self, Did};
use doze_containers_view::{Invocation, Line};
use doze_runspec::{ContainerRequest, Mount};
use serde_json::Value;
use std::time::{Duration, Instant};

/// How long a container has to end after Ctrl-C, or what else it was told, before it is said that it has not.
const IGNORED: Duration = Duration::from_secs(1);

/// What `run -d` did, a line a step, for a terminal.
fn steps(c: &Container, pulled: bool, took_ms: u64) -> Vec<Line> {
    let step =
        |name: &str, said: String| Line::new().good("✓").dim(format!(" {name:<8}")).text(said);
    let mut out = Vec::new();
    if pulled {
        out.push(step("image", format!("{} pulled", c.image)));
    }
    out.push(step("create", c.name.clone()).dim(format!("  {}", short_id(&c.id))));
    let in_time = match took_ms {
        0 => String::new(),
        ms => format!(" in {}", took(ms)),
    };
    out.push(step("start", format!("awake{in_time}")));
    out
}

/// `run -d`: at a terminal its steps, or the one line every verb says; anywhere else standard output is the container's
/// id alone, as Docker prints it (`ID=$(… run -d nginx)`), and the line is said on standard error.
struct Ran {
    verbed: Verbed,
    steps: Vec<Line>,
    id: String,
    /// Standard output is not a terminal.
    piped: bool,
}

impl Render for Ran {
    fn human(&self, p: Paint) -> String {
        if self.piped {
            return format!("{}\n", self.id);
        }
        if self.steps.is_empty() {
            return self.verbed.human(p);
        }
        p.block(&self.steps)
    }

    fn notes(&self, p: Paint) -> String {
        let line = match self.piped {
            true => self.verbed.human(p),
            false => String::new(),
        };
        line + &self.verbed.notes(p)
    }

    fn ids(&self) -> Vec<String> {
        vec![self.id.clone()]
    }

    fn doc(&self) -> Value {
        self.verbed.doc()
    }
}

/// The folders of this machine that `-v` names and that are not there: the engine makes them, as Docker does.
fn missing_folders(request: &ContainerRequest) -> Vec<String> {
    let bound = request.mounts.iter().filter_map(|m| match m {
        Mount::Bind { source, .. } => Some(source),
        _ => None,
    });
    bound
        .filter(|s| !std::path::Path::new(s).exists())
        .cloned()
        .collect()
}

fn say_made(x: &mut Run<'_, '_>, folders: &[String]) {
    if x.mode.quiet || x.mode.v2 || folders.is_empty() {
        return;
    }
    let lines: Vec<Line> = folders.iter().map(|f| shared_folders::made(f)).collect();
    let _ = write!(x.io.err, "{}", x.mode.err().block(&lines));
}

/// What ends a run before its program began exits as Docker's does (125), so a script can tell it from the program's own
/// code.
fn before_it_ran(p: Problem) -> Problem {
    let interrupted = p.code.exit == codes::INTERRUPTED.exit;
    let exit = if interrupted { p.code.exit } else { 125 };
    Problem {
        code: Code::of(p.code.id, exit, p.code.kind),
        ..p
    }
}

/// The container made, and whether its image had to be pulled first.
fn create(
    x: &mut Run<'_, '_>,
    (place, conn): (&Place, &mut Conn),
    a: &RunArgs,
) -> Result<(Container, bool), Problem> {
    let var = |n: &str| x.io.var(n);
    let request = super::request::request(a, &var).map_err(before_it_ran)?;
    super::networks::there(x, place, &request).map_err(before_it_ran)?;
    let make = || {
        Op::ContainerCreate(Box::new(Create {
            name: a.name.clone(),
            image: a.image().to_owned(),
            request: request.clone(),
            sleep: Sleep::Default,
            stack: None,
            auto_remove: a.rm,
        }))
    };
    let to = format!("to make a container of {}", a.image());
    let quick = wait::Wait {
        to: &to,
        wakes: false,
        usually: None,
    };
    let made_too = missing_folders(&request);
    let mut pulled = false;
    let made = match wait::said(x, quick, || conn.try_call(make()))?.0 {
        Err(f) if f.code == ErrorCode::NotFound => {
            if !x.mode.quiet && !x.mode.v2 {
                let line = verbs::pulling_first(a.image());
                let _ = write!(x.io.err, "{}", x.mode.err().block(&[line]));
            }
            pull_image(x, conn, a.image(), None).map_err(before_it_ran)?;
            pulled = true;
            wait::said(x, quick, || conn.try_call(make()))?.0
        }
        other => other,
    };
    let made = made.map_err(|f| {
        let taken = (f.code == ErrorCode::Conflict)
            .then(|| find(conn, a.name.as_deref()?, x.inv).ok())
            .flatten();
        let p = taken.map_or_else(|| problem::fault(&f), |c| verbs::name_taken(&c, x.inv));
        before_it_ran(p)
    });
    match made? {
        Answer::Container(c) => {
            say_made(x, &made_too);
            Ok(((*c).into(), pulled))
        }
        _ => Err(problem::unexpected("container.create")),
    }
}

/// Starts `made`, saying the wait; the container as it started, and how long that took when it was worth saying.
fn start(
    x: &mut Run<'_, '_>,
    place: &Place,
    made: &Container,
    vm: VmPhase,
    usually: Option<u64>,
) -> Result<(Container, Option<u64>), Problem> {
    let mut conn = Conn::open(x, place)?;
    let op = Op::ContainerStart {
        container: made.id.clone(),
    };
    let wakes = vm != VmPhase::Awake;
    let to = format!("to start {}", made.name);
    let (answer, took) = wait::said(
        x,
        wait::Wait {
            to: &to,
            wakes,
            usually,
        },
        move || conn.try_call(op),
    )?;
    let view = match answer {
        Ok(Answer::Container(c)) => *c,
        Ok(_) => return Err(problem::unexpected("container.start")),
        Err(f) => return Err(not_started(&f.message, f.exit_code.unwrap_or(125))),
    };
    Ok((
        view.into(),
        (wakes && took >= NOTICEABLE).then_some(millis(took)),
    ))
}

/// A start refused for a port already taken, in words that say which and what to do: the engine's own are
/// Docker's, which name an endpoint and no way out. The container `run` made is still there unless `--rm`.
/// The host ports `c` publishes.
fn published(c: &Container) -> impl Iterator<Item = u16> {
    container::ports(c).into_iter().filter_map(|p| p.host)
}

/// A start refused for a taken port, told with who has it among `others` and a `-p` to use instead.
fn said(
    p: Problem,
    made: &Container,
    others: &[Container],
    removed: bool,
    inv: &Invocation,
) -> Problem {
    let Some(at) = taken_port(&p.message) else {
        return p;
    };
    let port = at.rsplit_once(':').and_then(|(_, n)| n.parse::<u16>().ok());
    let holds = |c: &Container, n: u16| c.id != made.id && published(c).any(|h| h == n);
    // A sleeper still holds its ports: a connection to one wakes it.
    let up = |c: &Container| !matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited);
    let holder = port.and_then(|n| others.iter().find(|c| up(c) && holds(c, n)));
    let by = holder
        .map(|c| format!(", by {}", c.name))
        .unwrap_or_default();
    let instead = port.and_then(|n| {
        let inside = container::ports(made)
            .into_iter()
            .find(|p| p.host == Some(n))?
            .container;
        let other =
            (n.checked_add(1)?..=u16::MAX).find(|f| !others.iter().any(|c| holds(c, *f)))?;
        Some(format!("-p {other}:{inside}"))
    });
    let instead = instead.unwrap_or_else(|| "another -p (HOST:CONTAINER)".to_owned());
    let mut out = Problem::new(p.code, format!("{at} is taken already{by}"));
    if removed {
        return out.fix(format!("run it again with {instead}"));
    }
    let name = &made.name;
    out = out.note(format!("{name} was made and has not started"));
    out.fix(inv.cmd(&format!("rm {name}   (then run it with {instead})")))
}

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
/// `run -d`: started and left to run.
fn detached(
    x: &mut Run<'_, '_>,
    place: &Place,
    conn: &mut Conn,
    made: &Container,
    pulled: bool,
    engine: &EngineView,
) -> Outcome {
    let begun = x.now_ms();
    let (view, took_ms) = start(x, place, made, engine.vm, engine.wakes_in_ms).map_err(|p| {
        let others = conn.containers().unwrap_or_default();
        said(p, made, &others, false, x.inv)
    })?;
    let styled = x.mode.color_out && x.mode.columns.is_some();
    let steps = if styled {
        steps(&view, pulled, x.now_ms().saturating_sub(begun))
    } else {
        Vec::new()
    };
    let here = super::open::here(x);
    // At a terminal, a card says how to reach it; anywhere else, one line says what to type next.
    let notes = x
        .mode
        .columns
        .filter(|_| x.mode.color_err)
        .and_then(|width| card::ran_card(&view, here, x.inv, width))
        .unwrap_or_else(|| vec![verbs::ran_detached(&view, x.inv)]);
    let id = view.id.clone();
    let verbed = Verbed {
        acted: vec![Acted {
            view,
            did: Did::Started,
            took_ms,
        }],
        notes,
        here,
        refused: Vec::new(),
        left: Vec::new(),
    };
    Ok(Done::ok(Ran {
        verbed,
        steps,
        id,
        piped: !x.io.term.stdout,
    }))
}

pub(crate) fn run(x: &mut Run<'_, '_>, a: &RunArgs) -> Outcome {
    if !a.detach {
        super::stream::typed_into(x, (a.interactive, a.tty), "run")?;
    }
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let engine = conn.status()?;
    let (made, pulled) = create(x, (&place, &mut conn), a)?;
    if a.detach {
        return detached(x, &place, &mut conn, &made, pulled, &engine);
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
    let ends = ending::listen(&place, &made.id);
    if let Err(p) = start(x, &place, &made, engine.vm, engine.wakes_in_ms) {
        if a.rm {
            let _ = conn.try_call(Op::ContainerRemove {
                container: made.id.clone(),
                force: true,
                volumes: true,
            });
        }
        let others = conn.containers().unwrap_or_default();
        return Err(said(p, &made, &others, a.rm, x.inv));
    }
    let session = StreamTicket(made.id.clone());
    let how = How {
        tty: a.tty,
        stdin: a.interactive,
        reads: false,
        answers: Some(super::stream::answers(x, &place, session)),
        since: None,
    };
    let mut tick = attended(conn, &made);
    let carried = carry::carry(x, stream, how, true, &mut tick);
    over(x, (&place, &made, a.rm), carried, &ends, &mut tick)
}

/// What a run whose output is over ends with.
fn over(
    x: &mut Run<'_, '_>,
    (place, made, rm): (&Place, &Container, bool),
    carried: Carried,
    ends: &Listening,
    tick: &mut dyn FnMut(Tick) -> Next,
) -> Outcome {
    match carried.over {
        Over::ReaderGone => left(x, place, made, READER_GONE),
        Over::Unwritten => {
            left(x, place, made, 0)?;
            whole(&made.name, 0, carried.cut).map(|code| exited(i32::from(code)))
        }
        Over::Unanswered => Err(verbs::no_answer_left(&made.name, x.inv)),
        Over::Left => left(x, place, made, codes::INTERRUPTED.exit),
        Over::Told(signal) => told(x, place, made, signal),
        Over::Ended => {
            let now = Meanwhile {
                came: &carried.came.unwrap_or_else(|| x.io.host.signals()),
                tick,
            };
            let made_so = (made, rm, carried.detached);
            match ending::of(x, place, made_so, ends, now)? {
                End::Code(code) => {
                    let code = whole(&made.name, code_of(code), carried.cut)?;
                    Ok(exited(i32::from(code)))
                }
                End::Left => left(x, place, made, codes::INTERRUPTED.exit),
                End::Told(signal) => told(x, place, made, signal),
                End::Detached(c) => {
                    let line = verbs::ran_detached(&c, x.inv);
                    let _ = write!(x.io.err, "{}", x.mode.err().block(&[line]));
                    Ok(exited(0))
                }
            }
        }
    }
}

/// What is done for `made` while its output is carried: what asks this run to end, and the terminal's size, told to it.
fn attended(mut conn: Conn, made: &Container) -> impl FnMut(Tick) -> Next + use<> {
    let (id, name) = (made.id.clone(), made.name.clone());
    let (mut pressed, mut told) = (None::<Instant>, false);
    move |tick| {
        let op = match tick {
            // Docker's sig-proxy: Ctrl-C is the container's to act on; a second leaves it to itself.
            Tick::Told(_) if pressed.is_some() => return Next::Leave,
            Tick::Told(signal) => {
                pressed = Some(Instant::now());
                // What is said of a Ctrl-C is for who pressed it.
                told = signal != Signal::Interrupt;
                let told_it = conn.tell(Op::ContainerSignal {
                    container: id.clone(),
                    signal: signal.name().into(),
                });
                match told_it {
                    true => return Next::Go,
                    false if told => return Next::Leave,
                    false => {}
                }
                told = true;
                return Next::Say(verbs::no_answer_leave());
            }
            Tick::Passing => {
                let ignored = pressed.is_some_and(|at| at.elapsed() >= IGNORED);
                if !ignored || told {
                    return Next::Go;
                }
                told = true;
                return Next::Say(verbs::ignores_ctrl_c(&name));
            }
            Tick::Resized(cols, rows) => Op::StreamResize {
                stream: StreamTicket(id.clone()),
                cols,
                rows,
            },
        };
        conn.tell(op);
        Next::Go
    }
}

/// This run ends for `signal`, which its container is told too, as by Docker's client: a program that takes a closed terminal
/// for its end does so. One that goes on is left to run, and said to.
fn told(x: &mut Run<'_, '_>, place: &Place, made: &Container, signal: Signal) -> Outcome {
    let Some(mut conn) = Conn::quick(x, place) else {
        return Err(verbs::no_answer_left(&made.name, x.inv));
    };
    let _ = conn.try_call(Op::ContainerSignal {
        container: made.id.clone(),
        signal: signal.name().into(),
    });
    let since = Instant::now();
    while since.elapsed() < IGNORED
        && find(&mut conn, &made.id, x.inv).is_ok_and(|c| container::is_awake(&c))
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    left(x, place, made, signal.exit())
}

/// The run ends before its container: its reader went away, or the person pressed Ctrl-C again. The container is left to
/// run, and said to when it does.
fn left(x: &mut Run<'_, '_>, place: &Place, made: &Container, code: u8) -> Outcome {
    let Some(mut conn) = Conn::quick(x, place) else {
        return Err(verbs::no_answer_left(&made.name, x.inv));
    };
    if let Ok(c) = find(&mut conn, &made.id, x.inv)
        && container::is_awake(&c)
    {
        let line = verbs::still_runs(&c.name, x.inv);
        let _ = write!(x.io.err, "{}", x.mode.err().block(&[line]));
    }
    Ok(exited(i32::from(code)))
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
