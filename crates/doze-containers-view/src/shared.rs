//! A container that several projects share, acted on by its name: `doze containers sleep`, `restart`, `off`, `on`,
//! `reset` and `rm`. Every project that uses it feels the act, so each says which they are, and the ones that cut them
//! off or delete ask first. doze's own daemon for the shared containers does them, never the engine behind its back.

use crate::Container;
use crate::invocation::Invocation;
use crate::problem::{Problem, codes};
use crate::text::Line;
use doze_containers_proto::control::ContainerPhase;
use doze_containers_proto::shared as engine;
use doze_display::Reset;

/// The stack its container belongs to in the engine, where it is called `shared.<name>`: no project's stack may have
/// this name.
pub const STACK: &str = "shared";

/// One of them, as the daemon that runs them says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedContainer {
    /// `postgres-18`.
    pub name: String,
    /// The projects that use it, each as a person tells it from the others.
    pub projects: Vec<String>,
    /// Those of them whose folder is there and has no doze.hcl.
    pub unwritten: Vec<Unwritten>,
    /// Those that used it and whose folder is gone, each as it is said: `shop used it, from /code/shop, which is gone`.
    pub gone: Vec<String>,
    /// The connections that are open to it, from any of them.
    pub connections: u64,
    /// It sleeps, so there is nothing to put to sleep.
    pub asleep: bool,
    /// Why nobody can use it now, in its daemon's words; empty while they can.
    pub trouble: String,
}

/// A project that uses a shared container, and has no doze.hcl that says so any more: it may be on another git branch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unwritten {
    /// Its folder, by which it is let go of.
    pub dir: String,
    /// `shop's folder /code/shop has no doze.hcl now`.
    pub said: String,
}

/// What a person said yes to, before an act on a shared container.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Agreed {
    /// The names of the data that goes. Nothing else does.
    pub loses: Vec<String>,
    /// The folders of the projects that are let go of ([`Unwritten::dir`]).
    pub lets_go: Vec<String>,
}

impl SharedContainer {
    /// Whether `asked` is it: by its name, its address, or as the engine calls it.
    #[must_use]
    pub fn is(&self, asked: &str) -> bool {
        self.name == asked || block_of(asked) == Some(self.name.as_str())
    }

    /// `market and shop use it`.
    fn used(&self) -> String {
        match self.projects.as_slice() {
            [] => "no project uses it".to_owned(),
            [one] => format!("{one} uses it"),
            all => format!("{} use it", list(all)),
        }
    }
}

/// The shared container that `asked` can only mean, by its address or its name in the engine: `postgres-18` for
/// `shared.postgres-18` and `postgres-18.shared.doze`.
#[must_use]
pub fn block_of(asked: &str) -> Option<&str> {
    engine::name_of(asked).or_else(|| asked.strip_suffix(".shared.doze"))
}

/// How the container `c` of the engine came to be stopped: `Some(true)` when it was put down (doze did, when nobody used it
/// any more, or somebody asked for it), `Some(false)` when it ended by itself, `None` while it is not stopped. This alone
/// decides whether a shared one that no daemon runs reads as asleep, in the app and in `doze containers`.
#[must_use]
pub fn put_down(c: &Container) -> Option<bool> {
    (c.phase == ContainerPhase::Exited)
        .then(|| c.stopped_by.as_deref().is_some_and(|by| !by.is_empty()))
}

/// `a`, `a and b`, `a, b and c`.
fn list(all: &[String]) -> String {
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

/// Why a project that has no doze.hcl is not simply let go of.
pub const BRANCH: &str = "its doze.hcl may be on another git branch";

/// What is done to one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedAct {
    /// Asleep now; a connection wakes it.
    Sleep,
    Restart,
    /// Nothing wakes it until it is on again.
    Off,
    On,
    /// All that is in it deleted.
    Reset,
    /// It goes; its volumes, if it has any, stay.
    Remove,
    /// It goes, and its volumes with it.
    Delete,
}

impl SharedAct {
    /// The word after `doze containers`.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            SharedAct::Sleep => "sleep",
            SharedAct::Restart => "restart",
            SharedAct::Off => "off",
            SharedAct::On => "on",
            SharedAct::Reset => "reset",
            SharedAct::Remove => "rm",
            SharedAct::Delete => "rm -v",
        }
    }

    /// The command that does it to `name`.
    #[must_use]
    pub fn cmd(self, name: &str, inv: &Invocation) -> String {
        inv.cmd(&format!("{} {name}", self.word()))
    }

    /// Whether it takes `c` from projects that have no doze.hcl. A person says yes to that at a terminal; `-y` does not.
    #[must_use]
    pub fn lets_go(self, c: &SharedContainer) -> bool {
        matches!(self, SharedAct::Remove | SharedAct::Delete) && !c.unwritten.is_empty()
    }

    /// What is said before it is done to `c`, and the question. `None`: it is done without one.
    #[must_use]
    pub fn asks(self, c: &SharedContainer) -> Option<(Vec<Line>, String)> {
        let (name, who) = (&c.name, list(&c.projects));
        let used = !c.projects.is_empty();
        let (said, question) = match self {
            SharedAct::Restart | SharedAct::On => return None,
            SharedAct::Sleep if c.connections == 0 || c.asleep => return None,
            SharedAct::Sleep => (
                match c.connections {
                    1 => format!("{}, and its open connection is cut", c.used()),
                    n => format!("{}, and its {n} open connections are cut", c.used()),
                },
                format!("Put {name} to sleep?"),
            ),
            SharedAct::Off if !used => return None,
            SharedAct::Off => (
                format!(
                    "{}, and cannot connect to it until it is on again",
                    c.used()
                ),
                format!("Turn {name} off?"),
            ),
            SharedAct::Reset if used => (
                format!(
                    "everything in {name} is deleted, for {who}: it starts empty, and their tasks that need it run again"
                ),
                format!("Reset {name}?"),
            ),
            SharedAct::Reset => (
                format!("everything in {name} is deleted; no project uses it"),
                format!("Reset {name}?"),
            ),
            SharedAct::Remove => (
                format!(
                    "{name} goes, with all that is in none of its volumes; {}",
                    c.used()
                ),
                format!("Remove {name}?"),
            ),
            SharedAct::Delete => (
                format!(
                    "{name} goes, with its volumes and everything in them; {}",
                    c.used()
                ),
                format!("Delete {name}?"),
            ),
        };
        let mut lines = vec![Line::of(said)];
        // Moved, a project comes back for its data.
        lines.extend(c.gone.iter().cloned().map(Line::of));
        if !self.lets_go(c) {
            return Some((lines, question));
        }
        lines.extend(c.unwritten.iter().map(|u| Line::of(u.said.clone())));
        lines.push(Line::of(BRANCH.to_owned()));
        let gone = match self {
            SharedAct::Delete => "delete",
            _ => "remove",
        };
        Some((lines, format!("Let {who} go, and {gone} {name}?")))
    }

    /// Nobody can be asked, and there was no `-y`, or it is not enough.
    #[must_use]
    pub fn needs_a_yes(self, c: &SharedContainer, inv: &Invocation) -> Problem {
        if self.lets_go(c) {
            let p = Problem::new(
                codes::NEEDS_YES,
                format!("{} is not deleted: {}", c.name, c.used()),
            );
            let said = c.unwritten.iter().map(|u| u.said.clone());
            return said
                .chain([
                    BRANCH.to_owned(),
                    "-y does not let go of a project".to_owned(),
                ])
                .fold(p, Problem::note)
                .fix(format!(
                    "{}, at a terminal, which asks",
                    self.cmd(&c.name, inv)
                ));
        }
        let what = match self {
            SharedAct::Reset | SharedAct::Delete => "deletes data",
            SharedAct::Remove => "deletes what is in none of its volumes",
            _ => "cuts projects off",
        };
        let p = Problem::new(
            codes::NEEDS_YES,
            format!(
                "{} of a shared container {what} and will not guess",
                self.word()
            ),
        );
        let p = match self.asks(c) {
            Some((said, _)) => said.iter().fold(p, |p, l| p.note(l.plain())),
            None => p,
        };
        p.fix(format!("{} -y", self.cmd(&c.name, inv)))
    }

    /// What is said once it is done: the head (`postgres-18 is asleep`) and what the projects notice.
    #[must_use]
    pub fn done(self, c: &SharedContainer, inv: &Invocation) -> (String, String) {
        let (name, used) = (&c.name, !c.projects.is_empty());
        let closed = match c.connections {
            0 => String::new(),
            1 => "; its open connection was closed".to_owned(),
            n => format!("; its {n} open connections were closed"),
        };
        match self {
            SharedAct::Sleep => (
                match c.asleep {
                    true => format!("{name} is asleep already"),
                    false => format!("{name} is asleep"),
                },
                format!("{}{closed}; a connection wakes it", c.used()),
            ),
            SharedAct::Restart => (format!("{name} restarted"), format!("{}{closed}", c.used())),
            SharedAct::Off => (
                format!("{name} is off"),
                format!(
                    "{}{closed}; nothing wakes it until {}",
                    c.used(),
                    SharedAct::On.cmd(name, inv)
                ),
            ),
            SharedAct::On => (
                format!("{name} is on"),
                format!("{}; a connection wakes it", c.used()),
            ),
            SharedAct::Reset if used => (
                format!("{name} is empty"),
                format!("the tasks of {} that need it run again", list(&c.projects)),
            ),
            SharedAct::Reset => (format!("{name} is empty"), c.used()),
            SharedAct::Remove => (
                format!("{name} is removed"),
                "what is in a volume of its own stays for the next one of this name".to_owned(),
            ),
            SharedAct::Delete => (
                format!("{name} is deleted"),
                "a project that asks for it again gets a new, empty one".to_owned(),
            ),
        }
    }
}

/// What is said of `name`, put to sleep in its first start: that is cut, and so its next start is refused until a person has
/// said what becomes of its data.
#[must_use]
pub fn cut(name: &str) -> String {
    format!(
        "no connection wakes {name}: its first start was cut off, and `doze up` says what can be done"
    )
}

/// What `loses` names, a line each, under what an act that deletes data says before its question.
#[must_use]
pub fn by_name(loses: &Reset, home: Option<&str>) -> Vec<Line> {
    let deletes = match loses.deletes_said(home) {
        none if none.is_empty() => "there is nothing to delete".to_owned(),
        all => format!("it deletes {all}"),
    };
    let deletes = std::iter::once(deletes);
    deletes.chain(left(loses, home)).map(Line::of).collect()
}

/// What is not the container's to delete, and may hold its old data.
fn left(loses: &Reset, home: Option<&str>) -> Option<String> {
    let all = loses.leaves_said(home);
    (!all.is_empty()).then(|| format!("it leaves {all}, with what is in it"))
}

/// [`SharedAct::done`] of a reset of `c` that left something: it is not said to be empty when it may not be.
#[must_use]
pub fn but_left(
    c: &SharedContainer,
    lost: &Reset,
    (head, rest): (String, String),
    home: Option<&str>,
) -> (String, String) {
    let head = match lost.empty {
        true => head,
        false => format!("{} was reset", c.name),
    };
    match left(lost, home) {
        Some(left) => (head, format!("{left}; {rest}")),
        None => (head, rest),
    }
}

/// Why nothing of `c` can be deleted now; `None` when it can.
#[must_use]
pub fn stuck(c: &SharedContainer, loses: &Reset) -> Option<Problem> {
    (!loses.refused.is_empty()).then(|| {
        Problem::new(
            codes::ENGINE_REFUSED,
            format!("{} cannot be reset now, and nothing was deleted", c.name),
        )
        .note(loses.refused.clone())
        .fix("try again, once what is in the way is gone")
    })
}

/// `asked` is the name of a shared container and of another container in the engine.
#[must_use]
pub fn two(asked: &str, act: SharedAct, inv: &Invocation) -> Problem {
    Problem::new(
        codes::USAGE,
        format!("{asked} is a container that projects share, and another one in the engine"),
    )
    .fix(format!(
        "{}, for the shared one; the start of its id, for the other",
        act.cmd(&engine::container(asked), inv)
    ))
}

/// What is said under the list of containers of those that nobody can use now: the engine may not even have them. One
/// trouble is said once, for all that have it.
#[must_use]
pub fn troubles(all: &[SharedContainer]) -> Vec<Line> {
    let mut out: Vec<(&str, Vec<String>)> = Vec::new();
    for c in all.iter().filter(|c| !c.trouble.is_empty()) {
        match out.iter_mut().find(|(why, _)| *why == c.trouble) {
            Some((_, names)) => names.push(c.name.clone()),
            None => out.push((&c.trouble, vec![c.name.clone()])),
        }
    }
    let line = |(why, names): (&str, Vec<String>)| {
        Line::new().bright(list(&names)).text(format!(": {why}"))
    };
    out.into_iter().map(line).collect()
}

/// What is said under the list of containers of those that the engine does not have, among `all`; `has` says whether it
/// has a container of that name.
#[must_use]
pub fn not_made(all: &[SharedContainer], has: impl Fn(&str) -> bool) -> Vec<Line> {
    all.iter()
        .filter(|c| c.trouble.is_empty() && !has(&engine::container(&c.name)))
        .map(|c| {
            Line::new().bright(c.name.clone()).text(format!(
                ": {}; the engine has no container of it now, and the next connection makes one",
                c.used()
            ))
        })
        .collect()
}

/// Why `rm` leaves one that is used; `None` when nobody uses it, or only projects that a person can let go of.
#[must_use]
pub fn in_use(c: &SharedContainer) -> Option<Problem> {
    (c.projects.len() > c.unwritten.len()).then(|| {
        let p = Problem::new(
            codes::ENGINE_REFUSED,
            format!("{} is not deleted: {}", c.name, c.used()),
        );
        let unwritten = c.unwritten.iter().map(|u| u.said.clone());
        unwritten
            .fold(p, Problem::note)
            .fix("take it out of doze.hcl there, then doze up in that project")
    })
}

/// Shared and other containers named in one command.
#[must_use]
pub fn mixed(shared: &[&str], act: SharedAct, inv: &Invocation) -> Problem {
    Problem::new(
        codes::USAGE,
        "some of these containers are shared by projects, and some are not; nothing was done",
    )
    .fix(format!(
        "{}, then the others by themselves",
        act.cmd(&shared.join(" "), inv)
    ))
}

/// `off`, `on` or `reset` of a container that no project shares.
#[must_use]
pub fn not_shared(asked: &str, act: SharedAct, inv: &Invocation) -> Problem {
    let instead = match act {
        SharedAct::Off => inv.cmd(&format!("stop {asked}")),
        SharedAct::On => inv.cmd(&format!("start {asked}")),
        _ => "doze reset <service>, in the project it belongs to".to_owned(),
    };
    Problem::new(
        codes::ENGINE_NO_SUCH,
        format!("there is no shared container {asked}"),
    )
    .note(format!(
        "{} is for a container that projects share",
        inv.cmd(act.word())
    ))
    .fix(instead)
}

/// This program does not reach the daemon that runs them.
#[must_use]
pub fn unreached(name: &str, act: SharedAct, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_REFUSED,
        format!("{name} is a container that projects share: its own daemon acts on it"),
    )
    .note(format!("{} does not reach doze's daemons", inv.program()))
    .fix(act.cmd(name, &Invocation::doze()))
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
