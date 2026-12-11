//! `sleep [NAME…]`: with names, each container put to sleep now (`container.sleep`): it keeps its address and its
//! switch, and wakes on its next connection, where a stopped one stays off. What may sleep is the app's rule
//! (`page::sleep_refused`): awake or dozing, with an address. A doze stack's is put to sleep by its stack's daemon,
//! as `doze sleep <block>` in its folder does (`Host::stack_verb`), never by the engine behind the stack's back; with
//! doze not running the stack it is refused (exit 7, `doze up`). One asleep already is said, not refused. With no
//! name, the engine sleeps, as it always has (`power::stop`).

use super::Run;
use super::verbs::{container_of, find, refused};
use crate::args::SleepArgs;
use crate::out::{Done, Outcome, error};
use crate::place::{Conn, Place};
use crate::render::verbs::{Acted, Verbed};
use crate::{Host, StackRefused};
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{ContainerPhase, ContainerView, Op};
use doze_containers_view::engine::StopVerb;
use doze_containers_view::problem::{Problem, codes};
use doze_containers_view::stack::{self, Routed, StackVerb};
use doze_containers_view::verbs::{self, Did};
use doze_containers_view::{Invocation, Line};
use serde_json::Value;

/// The container `asked` names, as `stop` and the rest find it (its name, or the start of its id), else by its
/// `.doze` name, as `open` finds it.
fn resolve(conn: &mut Conn, asked: &str, inv: &Invocation) -> Result<ContainerView, Problem> {
    match find(conn, asked, inv) {
        Err(p) if p.code == codes::ENGINE_NO_SUCH => {
            let all = conn.containers()?;
            super::open::find(&all, asked).cloned().ok_or(p)
        }
        found => found,
    }
}

/// What was done to one container, and the stack whose daemon did it.
type Slept = (Acted, Option<Routed>);

fn sleep_one(
    conn: &mut Conn,
    host: &dyn Host,
    asked: &str,
    (fronted, inv): (bool, &Invocation),
) -> Result<Slept, Problem> {
    let before = resolve(conn, asked, inv)?;
    if let Some(p) = verbs::sleep_refusal(&before, fronted, inv) {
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
        return match host.stack_verb(&r.stack, &r.block, r.verb) {
            // As the engine keeps it now; what it was when the read fails.
            Ok(()) => {
                let now = find(conn, &before.name, inv).unwrap_or(before);
                Ok((acted(now, Did::Slept), Some(r)))
            }
            Err(StackRefused::Down) => Err(r.down()),
            Err(StackRefused::Unreached) => Err(r.unreached(inv)),
            Err(StackRefused::Said(p)) => Err(p),
        };
    }
    let op = Op::ContainerSleep {
        container: before.id.clone(),
    };
    match conn.try_call(op) {
        Ok(a) => Ok((acted(container_of(a, "container.sleep")?, Did::Slept), None)),
        Err(f) if f.code == ErrorCode::Unchanged => Ok((acted(before, Did::WasAsleep), None)),
        Err(f) => Err(refused(&f, asked, inv)),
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
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let fronted = super::open::front_door_held(x);
    let (mut acted, mut refused, mut first) = (Vec::new(), Vec::new(), None);
    let mut routed = Vec::new();
    let many = s.names.len() > 1;
    for asked in &s.names {
        match sleep_one(&mut conn, x.io.host, asked, (fronted, x.inv)) {
            Ok((a, r)) => {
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
        return Ok(Done::ok(slept(acted, Vec::new(), fronted, &routed)));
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
        view: crate::out::View::of(slept(acted, refused, fronted, &routed)),
        problem: Some(problem),
    })
}

/// What was done, with a line for each stack whose daemon was asked, and the line that tells sleep from stop once
/// something went to sleep.
fn slept(acted: Vec<Acted>, refused: Vec<Value>, fronted: bool, routed: &[Routed]) -> Verbed {
    let mut notes: Vec<Line> = routed
        .iter()
        .map(|r| {
            Line::new().dim(format!(
                "its stack {} put {} to sleep, as `doze sleep {}` does in its folder",
                r.stack, r.name, r.block
            ))
        })
        .collect();
    if acted.iter().any(|a| a.did == Did::Slept) {
        notes.push(Line::new().dim("asleep is not off: a connection wakes it"));
    }
    Verbed {
        acted,
        notes,
        fronted,
        refused,
    }
}
