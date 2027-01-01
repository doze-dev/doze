//! A container that several projects share, named to `sleep`, `stop`, `start`, `restart`, `rm`, `off`, `on` or `reset`:
//! doze's own daemon for them does it, never the engine behind its back. Which projects it touches is said, and what
//! cuts them off or deletes is asked first (`doze_containers_view::shared` has the words).

use super::Run;
use super::verbs::find;
use crate::args::Shared;
use crate::out::{Done, Outcome, Render, View, doc, list};
use crate::paint::Paint;
use crate::place::{self, Conn};
use doze_containers_view::problem::Problem;
use doze_containers_view::shared::{self, Agreed, STACK, SharedAct, SharedContainer};
use doze_containers_view::verbs::stack_of;
use doze_containers_view::{Invocation, Line};
use doze_display::Reset;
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
    let may = may_be(x, act, asked, &ours);
    Some(may.and_then(|()| {
        let mut ours = lost(x, act, ours)?;
        if matches!(act, SharedAct::Sleep | SharedAct::Off | SharedAct::Restart) {
            for c in &mut ours {
                let its = (STACK, c.container.name.as_str());
                c.cut = super::stacked::warned(x.io.host, x.io.err, its);
            }
        }
        agreed(x, act, &ours)?;
        acted(x, act, ours)
    }))
}

/// One of them, and what of it is deleted and left, when `act` deletes data.
struct Named {
    container: SharedContainer,
    loses: Option<Reset>,
    /// What its daemon said once it was done.
    said: String,
    /// It cut its first start.
    cut: bool,
}

/// Each with what `act` deletes of it, asked first: a person agrees to that by name, and nothing else goes.
fn lost(
    x: &Run<'_, '_>,
    act: SharedAct,
    ours: Vec<&SharedContainer>,
) -> Result<Vec<Named>, Problem> {
    let deletes = matches!(act, SharedAct::Reset | SharedAct::Delete);
    let one = |c: &SharedContainer| {
        let loses = match deletes {
            true => Some(x.io.host.shared_reset(&c.name)?),
            false => None,
        };
        match loses.as_ref().and_then(|l| shared::stuck(c, l)) {
            Some(p) => Err(p),
            None => Ok(Named {
                container: c.clone(),
                loses,
                said: String::new(),
                cut: false,
            }),
        }
    };
    ours.into_iter().map(one).collect()
}

/// What keeps it from being done: another container of the name, and projects that still use one that is to go.
fn may_be(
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
    Ok(())
}

/// The person's yes to each, before anything is done to one.
fn agreed(x: &mut Run<'_, '_>, act: SharedAct, ours: &[Named]) -> Result<(), Problem> {
    let home = doze_display::home();
    for one in ours {
        let c = &one.container;
        let Some((mut said, question)) = act.asks(c).filter(|_| !x.mode.yes || act.lets_go(c))
        else {
            continue;
        };
        let loses = one.loses.as_ref();
        let names = loses.map_or_else(Vec::new, |l| shared::by_name(l, home.as_deref()));
        said.extend(names.iter().cloned());
        match x.confirm(&said, &question) {
            Some(true) => {}
            Some(false) => return Err(Problem::declined("nothing was done")),
            None => {
                let p = act.needs_a_yes(c, x.inv);
                return Err(names.iter().fold(p, |p, l| p.note(l.plain())));
            }
        }
    }
    Ok(())
}

/// Whether the engine has a container of this very name that is not a shared one. With no engine to ask there is none.
fn another(x: &mut Run<'_, '_>, name: &str) -> bool {
    let place = place::of(x.io);
    let found = Conn::open(x, &place).and_then(|mut conn| find(&mut conn, name, x.inv));
    found.is_ok_and(|v| v.name == name && stack_of(&v).is_none_or(|(stack, _)| stack != STACK))
}

fn acted(x: &mut Run<'_, '_>, act: SharedAct, ours: Vec<Named>) -> Outcome {
    let mut done = Did {
        act,
        inv: *x.inv,
        containers: Vec::new(),
    };
    for mut c in ours {
        let agreed = Agreed {
            loses: c.loses.as_ref().map(Reset::agreed).unwrap_or_default(),
            lets_go: match act.lets_go(&c.container) {
                true => c
                    .container
                    .unwritten
                    .iter()
                    .map(|u| u.dir.clone())
                    .collect(),
                false => Vec::new(),
            },
        };
        match x.io.host.shared_act(&c.container.name, act, &agreed) {
            Ok(said) => {
                c.said = said;
                done.containers.push(c);
            }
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
    containers: Vec<Named>,
}

impl Render for Did {
    fn human(&self, p: Paint) -> String {
        let home = doze_display::home();
        let lines: Vec<Line> = self
            .containers
            .iter()
            .map(|c| {
                if !c.said.is_empty() {
                    return Line::new().good("✓").text(format!(" {}", c.said));
                }
                let said = self.act.done(&c.container, &self.inv);
                let (head, rest) = match (self.act, &c.loses) {
                    (SharedAct::Reset, Some(l)) => {
                        shared::but_left(&c.container, l, said, home.as_deref())
                    }
                    (SharedAct::Sleep, _) if c.cut => (said.0, shared::cut(&c.container.name)),
                    _ => said,
                };
                Line::new()
                    .good("✓")
                    .text(format!(" {head} "))
                    .dim(format!("· {rest}"))
            })
            .collect();
        p.block(&lines)
    }

    fn doc(&self) -> Value {
        let one = |n: &Named| {
            let c = &n.container;
            let mut about = json!({
                "name": c.name,
                "did": self.act.word(),
                "projects": c.projects,
                "closedConnections": if self.act == SharedAct::On { 0 } else { c.connections },
            });
            if let (Some(l), Some(about)) = (&n.loses, about.as_object_mut()) {
                let names = |all: &[doze_display::ResetItem]| -> Value {
                    all.iter().map(|i| i.name.as_str()).collect()
                };
                about.insert("deleted".into(), names(&l.deletes));
                about.insert("left".into(), names(&l.leaves));
            }
            doc("SharedContainer", about)
        };
        match self.containers.as_slice() {
            [c] => one(c),
            all => list(all.iter().map(one).collect()),
        }
    }
}
