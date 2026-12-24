//! A container that several projects share, named to `sleep`, `stop`, `start`, `restart`, `rm`, `off`, `on` or `reset`:
//! doze's own daemon for them does it, never the engine behind its back. Which projects it touches is said, and what
//! cuts them off or deletes is asked first (`doze_containers_view::shared` has the words).

use super::Run;
use super::verbs::find;
use crate::args::Shared;
use crate::out::{Done, Outcome, Render, View, doc, list};
use crate::paint::Paint;
use crate::place::{Conn, Place};
use doze_containers_view::problem::Problem;
use doze_containers_view::shared::{self, STACK, SharedAct, SharedContainer};
use doze_containers_view::verbs::stack_of;
use doze_containers_view::{Invocation, Line};
use serde_json::{Value, json};

/// `off`, `on` and `reset`, which are for shared containers alone.
pub(crate) fn only(x: &mut Run<'_, '_>, act: SharedAct, s: &Shared) -> Outcome {
    if let Some(done) = named(x, act, &s.names) {
        return done;
    }
    let first = s.names.first().map(String::as_str).unwrap_or_default();
    Err(match shared::block_of(first) {
        Some(name) if x.inv.program() == Invocation::dzc().program() => {
            shared::unreached(name, act, x.inv)
        }
        _ => shared::not_shared(first, act, x.inv),
    })
}

/// `act` on the shared containers `asked` names. `None`: it names none, and the engine or a stack is the one to ask.
pub(crate) fn named(x: &mut Run<'_, '_>, act: SharedAct, asked: &[String]) -> Option<Outcome> {
    let all = match x.io.host.shared() {
        Ok(all) => all,
        Err(p) => return Some(Err(p)),
    };
    let mut ours: Vec<&SharedContainer> = Vec::new();
    let mut other = false;
    for name in asked {
        match all.iter().find(|c| c.is(name)) {
            Some(c) if ours.contains(&c) => {}
            Some(c) => ours.push(c),
            None => other = true,
        }
    }
    if ours.is_empty() {
        return None;
    }
    if other {
        let names: Vec<&str> = ours.iter().map(|c| c.name.as_str()).collect();
        return Some(Err(shared::mixed(&names, act, x.inv)));
    }
    Some(agreed(x, act, asked, &ours).and_then(|()| acted(x, act, &ours)))
}

/// Everything that may keep it from being done, before anything is: another container of the name, projects that still
/// use one that is to go, and the person's no.
fn agreed(
    x: &mut Run<'_, '_>,
    act: SharedAct,
    asked: &[String],
    ours: &[&SharedContainer],
) -> Result<(), Problem> {
    for c in ours.iter().filter(|c| asked.contains(&c.name)) {
        if another(x, &c.name) {
            return Err(shared::two(&c.name, act, x.inv));
        }
    }
    if matches!(act, SharedAct::Remove | SharedAct::Delete)
        && let Some(p) = ours.iter().find_map(|c| shared::in_use(c))
    {
        return Err(p);
    }
    for c in ours {
        let Some((said, question)) = act.asks(c).filter(|_| !x.mode.yes) else {
            continue;
        };
        match x.confirm(&said, &question) {
            Some(true) => {}
            Some(false) => return Err(Problem::declined("nothing was done")),
            None => return Err(act.needs_a_yes(c, x.inv)),
        }
    }
    Ok(())
}

/// Whether the engine has a container of this very name that is not a shared one. With no engine to ask there is none.
fn another(x: &mut Run<'_, '_>, name: &str) -> bool {
    let place = Place::of(x.io);
    let found = Conn::open(x, &place).and_then(|mut conn| find(&mut conn, name, x.inv));
    found.is_ok_and(|v| v.name == name && stack_of(&v).is_none_or(|(stack, _)| stack != STACK))
}

fn acted(x: &mut Run<'_, '_>, act: SharedAct, ours: &[&SharedContainer]) -> Outcome {
    let mut done = Did {
        act,
        inv: *x.inv,
        containers: Vec::new(),
    };
    for c in ours {
        match x.io.host.shared_act(&c.name, act) {
            Ok(()) => done.containers.push((*c).clone()),
            Err(p) if done.containers.is_empty() => return Err(p),
            Err(p) => {
                return Ok(Done {
                    view: View::of(done),
                    problem: Some(p),
                });
            }
        }
    }
    Ok(Done::ok(done))
}

/// What was done, and to which.
struct Did {
    act: SharedAct,
    inv: Invocation,
    containers: Vec<SharedContainer>,
}

impl Render for Did {
    fn human(&self, p: Paint) -> String {
        let lines: Vec<Line> = self
            .containers
            .iter()
            .map(|c| {
                let (head, rest) = self.act.done(c, &self.inv);
                Line::new()
                    .good("✓")
                    .text(format!(" {head} "))
                    .dim(format!("· {rest}"))
            })
            .collect();
        p.block(&lines)
    }

    fn doc(&self) -> Value {
        let one = |c: &SharedContainer| {
            doc(
                "SharedContainer",
                json!({
                    "name": c.name,
                    "did": self.act.word(),
                    "projects": c.projects,
                    "closedConnections": if self.act == SharedAct::On { 0 } else { c.connections },
                }),
            )
        };
        match self.containers.as_slice() {
            [c] => one(c),
            all => list(all.iter().map(one).collect()),
        }
    }
}
