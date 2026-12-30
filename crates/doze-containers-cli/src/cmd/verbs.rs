//! The containers' verbs that answer at once: `start`, `stop`, `restart`, `rm`, `pull`, `images`, `inspect`. Each
//! named container is acted on in turn; one that fails is said and the others still go, as Docker's do, and the run
//! exits with the first failure's code. Starting wakes what needs waking, said as every wake is. A doze stack's
//! container is stopped and started by its stack's daemon ([`super::stacked`]).

use super::Run;
use super::stacked::{self, Turned};
use super::wait::{self, NOTICEABLE, millis};
use crate::args::{Names, PullArgs, RmArgs, StopArgs};
use crate::out::{Done, Outcome};
use crate::place::{self, Conn, Place};
use crate::render::verbs::{Acted, Images, Inspected, Pulled, Verbed};
use doze_containers_client::control::{
    Answer, ContainerPhase, EventKind, ImageView, Op, Platform, PullProgress, VmPhase, VolumeView,
};
use doze_containers_client::{ErrorCode, Fault};
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::left_volumes;
use doze_containers_view::problem::{self, Problem};
use doze_containers_view::pull::Pull;
use doze_containers_view::registry_said;
use doze_containers_view::shared::SharedAct;
use doze_containers_view::verbs::{self, Did};
use doze_containers_view::{Invocation, Line};

/// The engine's refusal of something done to a container. What to do about it goes by its code, never by a word in its
/// message: "running" is in the refusal of a removal and in that of a command in a stopped container.
pub(crate) fn refused(f: &Fault, inv: &Invocation) -> Problem {
    match f.code {
        ErrorCode::NotFound => verbs::no_such(&f.message, inv),
        _ => problem::fault(f),
    }
}

/// The refusal of something that only a running container does, its state looked at again: one that is stopped is said to
/// be, with how it is started.
pub(crate) fn needs_running(conn: &mut Conn, (f, id): (&Fault, &str), inv: &Invocation) -> Problem {
    if f.code == ErrorCode::Conflict
        && let Ok(c) = find(conn, id, inv)
    {
        if let Some(stopped) = verbs::not_running(&c, inv) {
            return stopped;
        }
        // Only the refusal knows: to the control protocol a paused container is a running one.
        if f.message.contains("is paused") {
            return verbs::paused(&c.name, inv);
        }
    }
    refused(f, inv)
}

pub(crate) fn container_of(a: Answer, op: &str) -> Result<Container, Problem> {
    match a {
        Answer::Container(c) => Ok((*c).into()),
        _ => Err(problem::unexpected(op)),
    }
}

/// One container, as the engine keeps it (never wakes anything).
pub(crate) fn find(conn: &mut Conn, name: &str, inv: &Invocation) -> Result<Container, Problem> {
    let op = Op::ContainerInspect {
        container: name.to_owned(),
    };
    match conn.try_call(op) {
        Ok(a) => container_of(a, "container.inspect"),
        Err(f) => Err(refused(&f, inv)),
    }
}

/// Each name in turn: what was done, the notes, and the first refusal.
pub(crate) struct Each {
    acted: Vec<Acted>,
    notes: Vec<Line>,
    problem: Option<Problem>,
    /// Whether the front door is held, read with the first answer.
    here: Here,
    /// The unnamed volumes that `rm` left, with their container's id.
    left: Vec<(String, VolumeView)>,
}

impl Each {
    pub(crate) fn new() -> Each {
        Each {
            acted: Vec::new(),
            notes: Vec::new(),
            problem: None,
            here: Here::Ports,
            left: Vec::new(),
        }
    }

    pub(crate) fn take(&mut self, x: &mut Run<'_, '_>, r: Result<Turned, Problem>) {
        if self.acted.is_empty() {
            self.here = super::open::here(x);
        }
        match r {
            Ok((mut a, notes)) => {
                super::tell(x, &mut a.view);
                self.acted.push(a);
                self.notes.extend(notes);
            }
            Err(p) if self.problem.is_none() => self.problem = Some(p),
            // Every refusal after the first is said as it happens; the first ends the run.
            Err(p) => {
                let _ = write!(x.io.err, "{}", crate::out::problem(&p, x.mode.err()));
            }
        }
    }

    /// Says and writes down which of `all`, the volumes before `c` was removed, stay without it and without a name.
    fn leaves(&mut self, x: &Run<'_, '_>, c: &Container, all: &[VolumeView]) {
        let left = left_volumes::of(c, all);
        let Some(line) = left_volumes::stays(&c.name, &left, x.inv) else {
            return;
        };
        self.notes.push(line);
        super::left_volumes::note(&x.io.home, c, &left, all);
        self.left
            .extend(left.into_iter().map(|v| (c.id.clone(), v.clone())));
    }

    pub(crate) fn done(self) -> Outcome {
        if self.acted.is_empty() {
            return Err(self
                .problem
                .unwrap_or_else(|| problem::unexpected("nothing named")));
        }
        Ok(Done {
            view: crate::out::View::of(Verbed {
                acted: self.acted,
                notes: self.notes,
                here: self.here,
                refused: Vec::new(),
                left: self.left,
            }),
            problem: self.problem,
        })
    }
}

/// Starts (or wakes) one container, saying the wait when the VM or the container sleeps; a stack's is turned on.
fn start_one(x: &mut Run<'_, '_>, place: &Place, name: &str) -> Result<Turned, Problem> {
    let mut conn = Conn::open(x, place)?;
    let before = find(&mut conn, name, x.inv)?;
    if let Some(turned) = stacked::on(&mut conn, x.io.host, before.clone(), x.inv) {
        return turned;
    }
    let engine = conn.status()?;
    let asleep = before.phase == ContainerPhase::Asleep;
    let wakes = asleep || engine.vm != VmPhase::Awake;
    let op = Op::ContainerStart {
        container: before.id.clone(),
    };
    let to = format!("to start {}", before.name);
    let (answer, took) = wait::said(
        x,
        wait::Wait {
            to: &to,
            wakes,
            usually: engine.wakes_in_ms,
        },
        move || conn.try_call(op),
    )?;
    let (view, did) = match answer {
        Ok(a) => (
            container_of(a, "container.start")?,
            if asleep { Did::Woke } else { Did::Started },
        ),
        Err(f) if f.code == ErrorCode::Unchanged => (before, Did::WasRunning),
        Err(f) => return Err(refused(&f, x.inv)),
    };
    let took_ms = (wakes && took >= NOTICEABLE).then_some(millis(took));
    Ok((Acted { view, did, took_ms }, Vec::new()))
}

/// `start NAME…`.
pub(crate) fn start(x: &mut Run<'_, '_>, n: &Names) -> Outcome {
    if n.names.is_empty() {
        return Err(verbs::engine_verb("start", "", x.inv));
    }
    if let Some(done) = super::shared::named(x, SharedAct::On, &n.names) {
        return done;
    }
    let place = place::of(x.io);
    let mut each = Each::new();
    for name in &n.names {
        let r = start_one(x, &place, name);
        each.take(x, r);
    }
    each.done()
}

fn stop_one(
    x: &mut Run<'_, '_>,
    (place, conn): (&Place, &mut Conn),
    name: &str,
    time: Option<u32>,
) -> Result<Turned, Problem> {
    let inv = x.inv;
    let told = (x.io.host, &mut *x.io.err as &mut dyn std::io::Write);
    let before = find(conn, name, inv)?;
    if let Some(turned) = stacked::off(conn, told, before.clone(), inv) {
        return turned;
    }
    let op = Op::ContainerStop {
        container: before.id.clone(),
        grace_secs: time,
    };
    let (view, did) = match conn.try_call(op) {
        Ok(a) => (container_of(a, "container.stop")?, Did::Stopped),
        Err(f) if f.code == ErrorCode::Unchanged && super::between_tries::is(place, &before) => (
            super::between_tries::stop(conn, &before, inv)?,
            Did::Stopped,
        ),
        Err(f) if f.code == ErrorCode::Unchanged => (before, Did::WasStopped),
        Err(f) => return Err(refused(&f, inv)),
    };
    let acted = Acted {
        view,
        did,
        took_ms: None,
    };
    Ok((acted, Vec::new()))
}

/// The names of `stop` and `restart`, or the engine's verb it used to be.
fn named<'a>(verb: &str, s: &'a StopArgs, inv: &Invocation) -> Result<&'a [String], Problem> {
    match (s.names.is_empty(), s.force) {
        (true, force) => Err(verbs::engine_verb(
            verb,
            if force { " --force" } else { "" },
            inv,
        )),
        (false, true) => Err(verbs::engine_flag(verb, "--force", inv)),
        (false, false) => Ok(&s.names),
    }
}

/// `stop NAME…`: a container a doze stack owns is turned off by its stack's daemon, and said so.
pub(crate) fn stop(x: &mut Run<'_, '_>, s: &StopArgs) -> Outcome {
    let names = named("stop", s, x.inv)?;
    if let Some(done) = super::shared::named(x, SharedAct::Off, names) {
        return done;
    }
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let mut each = Each::new();
    for name in names {
        let r = stop_one(x, (&place, &mut conn), name, s.time);
        each.take(x, r);
    }
    each.done()
}

/// `restart NAME…`: stopped, then started.
pub(crate) fn restart(x: &mut Run<'_, '_>, s: &StopArgs) -> Outcome {
    let names = named("restart", s, x.inv)?;
    if let Some(done) = super::shared::named(x, SharedAct::Restart, names) {
        return done;
    }
    let place = place::of(x.io);
    let mut each = Each::new();
    for name in names {
        let r = Conn::open(x, &place)
            .and_then(|mut conn| stop_one(x, (&place, &mut conn), name, s.time))
            .and_then(|(_, mut said)| {
                let (mut a, more) = start_one(x, &place, name)?;
                a.did = Did::Restarted;
                said.extend(more);
                Ok((a, said))
            });
        each.take(x, r);
    }
    each.done()
}

/// `rm NAME…`.
pub(crate) fn rm(x: &mut Run<'_, '_>, r: &RmArgs) -> Outcome {
    let act = if r.volumes {
        SharedAct::Delete
    } else {
        SharedAct::Remove
    };
    if let Some(done) = super::shared::named(x, act, &r.names) {
        return done;
    }
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let mut each = Each::new();
    for name in &r.names {
        let mut volumes = Vec::new();
        let gone = find(&mut conn, name, x.inv).and_then(|view| {
            if !r.volumes
                && let Ok(Answer::Volumes(all)) = conn.try_call(Op::VolumeList)
            {
                volumes = all;
            }
            let op = Op::ContainerRemove {
                container: view.id.clone(),
                force: r.force,
                volumes: r.volumes,
            };
            conn.try_call(op).map_err(|f| match f.code {
                ErrorCode::Conflict if !r.force && verbs::not_running(&view, x.inv).is_none() => {
                    verbs::rm_running(&f.message, name, x.inv)
                }
                _ => refused(&f, x.inv),
            })?;
            Ok(view)
        });
        if let Ok(view) = &gone
            && let Some(lines) = doze_containers_view::stack_remove::rm_note(view)
        {
            each.notes.extend(lines);
        }
        if let Ok(view) = &gone {
            each.leaves(x, view, &volumes);
        }
        let acted = gone.map(|view| {
            let a = Acted {
                view,
                did: Did::Removed,
                took_ms: None,
            };
            (a, Vec::new())
        });
        each.take(x, acted);
    }
    each.done()
}

/// Pulls `image`, for `platform` or this machine's, on `conn`, saying how it goes on stderr (redrawn on a terminal, the last line piped).
pub(crate) fn pull_image(
    x: &mut Run<'_, '_>,
    conn: &mut Conn,
    image: &str,
    platform: Option<Platform>,
) -> Result<ImageView, Problem> {
    let op = Op::ImagePull {
        reference: image.to_owned(),
        platform,
    };
    let tty = x.io.term.stderr && !x.mode.v2 && !x.mode.quiet;
    let (mut pull, mut ready) = (Pull::default(), None);
    let p = x.mode.err();
    let err = &mut *x.io.err;
    conn.0
        .stream(op, |e| {
            if let EventKind::Pull(step) = &e.kind {
                pull.apply(step);
                if tty {
                    let _ = write!(err, "\r\x1b[K  {}", p.cmd(&pull.line()));
                    let _ = err.flush();
                }
                if let PullProgress::Ready(i) = step {
                    ready = Some(i.clone());
                }
            }
            true
        })
        .map_err(
            |f| match doze_containers_view::platform::instead(&f.message) {
                // Once it is here, `run` takes it.
                Some(p) => {
                    let pull = format!("pull --platform {p} {image}");
                    problem::fault(&f).fix(x.inv.cmd(&pull))
                }
                None => {
                    registry_said::refused(image, &f.message).unwrap_or_else(|| problem::fault(&f))
                }
            },
        )?;
    if tty {
        let _ = write!(x.io.err, "\r\x1b[K");
    }
    ready.ok_or_else(|| problem::unexpected("image.pull"))
}

/// `pull IMAGE`.
pub(crate) fn pull(x: &mut Run<'_, '_>, a: &PullArgs) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let image = pull_image(x, &mut conn, &a.image, a.platform.clone())?;
    Ok(Done::ok(Pulled(image)))
}

/// `images`: never wakes anything.
pub(crate) fn images(x: &mut Run<'_, '_>) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let items = match conn.call(Op::ImageList)? {
        Answer::Images(i) => i,
        _ => return Err(problem::unexpected("image.list")),
    };
    Ok(Done::ok(Images {
        items,
        now_ms: x.now_ms(),
    }))
}

/// `inspect NAME…`: never wakes anything.
pub(crate) fn inspect(x: &mut Run<'_, '_>, names: &[String]) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let mut all = Vec::new();
    for name in names {
        all.push(find(&mut conn, name, x.inv)?);
    }
    Ok(Done::ok(Inspected {
        all,
        here: super::open::here(x),
    }))
}
