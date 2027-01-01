//! `sleep [NAME…]`: with names, each container put to sleep now (`container.sleep`): it keeps its address and its
//! switch, and wakes on its next connection, where a stopped one stays off. What may sleep is the app's rule
//! (`page::sleep_refused`): awake or dozing, with an address. A doze stack's is put to sleep by its stack's daemon,
//! as `doze sleep <block>` in its folder does (`Host::stack_verb`), never by the engine behind the stack's back; with
//! doze not running the stack it is refused (exit 7, `doze up`). One asleep already is said, not refused. With no
//! name, the engine sleeps, as it always has (`power::stop`).

use super::Run;
use super::verbs::{container_of, find, refused};
use crate::Host;
use crate::args::SleepArgs;
use crate::out::{Done, Outcome, error};
use crate::place::{self, Conn};
use crate::render::verbs::{Acted, Verbed};
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{ContainerPhase, Op};
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::engine::StopVerb;
use doze_containers_view::problem::{Problem, codes};
use doze_containers_view::shared::{self, SharedAct};
use doze_containers_view::stack::{self, Routed, StackVerb};
use doze_containers_view::verbs::{self, Did};
use doze_containers_view::{Invocation, Line};
use serde_json::Value;

/// The container `asked` names, as `stop` and the rest find it (its name, or the start of its id), else by its
/// `.doze` name, as `open` finds it.
fn resolve(conn: &mut Conn, asked: &str, inv: &Invocation) -> Result<Container, Problem> {
    match find(conn, asked, inv) {
        Err(p) if p.code == codes::ENGINE_NO_SUCH => {
            let all = conn.containers()?;
            super::open::find(&all, asked).cloned().ok_or(p)
        }
        found => found,
    }
}

/// What was done to one container, and the stack whose daemon did it, with whether that cut its first start.
type Slept = (Acted, Option<(Routed, bool)>);

fn sleep_one(
    conn: &mut Conn,
    (host, err): (&dyn Host, &mut dyn std::io::Write),
    asked: &str,
    (here, inv): (Here, &Invocation),
) -> Result<Slept, Problem> {
    let before = resolve(conn, asked, inv)?;
    if let Some(p) = verbs::sleep_refusal(&before, here, inv) {
        return Err(p);
    }
    let acted = |view, did| Acted {
        view,
        did,
        took_ms: None,
    };
    if before.phase == ContainerPhase::Asleep {
        return Ok((acted(before, Did::WasAsleep), None));
    }
    if let Some(r) = stack::route(&before, StackVerb::Sleep) {
        let cut = super::stacked::warned(host, err, (&r.stack, &r.block));
        super::stacked::ask(host, &r, inv)?;
        let now = super::stacked::checked(conn, host, &r, before, inv)?;
        return Ok((acted(now, Did::Slept), Some((r, cut))));
    }
    let op = Op::ContainerSleep {
        container: before.id.clone(),
        if_unused: false,
    };
    match conn.try_call(op) {
        Ok(a) => Ok((acted(container_of(a, "container.sleep")?, Did::Slept), None)),
        Err(f) if f.code == ErrorCode::Unchanged => Ok((acted(before, Did::WasAsleep), None)),
        Err(f) => Err(refused(&f, inv)),
    }
}

/// `sleep NAME…`, or with none the engine. The run exits with the first refusal's code. For a person each refusal is
/// said as it happens, in the order typed; in `-o json` each is an item of the result, and the first is the error.
pub(crate) fn run(x: &mut Run<'_, '_>, s: &SleepArgs) -> Outcome {
    if s.names.is_empty() {
        return super::power::stop(x, s.force, StopVerb::Sleep);
    }
    if s.force {
        return Err(verbs::sleep_force_named(x.inv));
    }
    if let Some(done) = super::shared::named(x, SharedAct::Sleep, &s.names) {
        return done;
    }
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let here = super::open::here(x);
    let (mut acted, mut refused, mut first) = (Vec::new(), Vec::new(), None);
    let mut routed = Vec::new();
    let many = s.names.len() > 1;
    for asked in &s.names {
        let told = (x.io.host, &mut *x.io.err as &mut dyn std::io::Write);
        match sleep_one(&mut conn, told, asked, (here, x.inv)) {
            Ok((mut a, r)) => {
                super::tell(x, &mut a.view);
                acted.push(a);
                routed.extend(r);
            }
            Err(p) => {
                if !x.mode.v2 && many {
                    let _ = write!(x.io.err, "{}", crate::out::problem(&p, x.mode.err()));
                }
                let mut d = error(&p);
                if let Value::Object(m) = &mut d {
                    m.insert("container".into(), asked.clone().into());
                }
                refused.push(d);
                first.get_or_insert(p);
            }
        }
    }
    let Some(p) = first else {
        return Ok(Done::ok(slept(acted, Vec::new(), here, &routed)));
    };
    if !many {
        return Err(p);
    }
    let problem = if x.mode.v2 {
        p
    } else {
        // Said already: only its exit code is left to give.
        Problem {
            plain: true,
            message: String::new(),
            ..p
        }
    };
    Ok(Done {
        view: crate::out::View::of(slept(acted, refused, here, &routed)),
        problem: Some(problem),
    })
}

/// What was done, with a line for each stack whose daemon was asked, and the line that tells sleep from stop once
/// something went to sleep. One whose first start was cut has another: a connection does not wake it.
fn slept(acted: Vec<Acted>, refused: Vec<Value>, here: Here, routed: &[(Routed, bool)]) -> Verbed {
    let mut notes: Vec<Line> = (routed.iter())
        .map(|(r, _)| super::stacked::said(r))
        .collect();
    let cut = routed.iter().filter(|(_, cut)| *cut);
    let cut: Vec<Line> = cut
        .map(|(r, _)| Line::new().dim(shared::cut(&r.name)))
        .collect();
    let slept = acted.iter().filter(|a| a.did == Did::Slept).count();
    if slept > cut.len() {
        notes.push(Line::new().dim("asleep is not off: a connection wakes it"));
    }
    notes.extend(cut);
    Verbed {
        acted,
        notes,
        here,
        refused,
        left: Vec::new(),
    }
}
