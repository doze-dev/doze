//! A container as every surface shows it: its mark and state word (doze-display's, so it reads like a module), its
//! address, its memory (in brackets what it held when it fell asleep), how long it has been so, its project; the
//! list's order, groups and the lines under it.

use crate::Container;
use crate::Here;
use crate::docker::Docker;
use crate::engine;
use crate::format::{bytes, count, held, seconds, span};
use crate::invocation::{Invocation, Os};
use crate::text::{Line, Mark};
use crate::wake;
use doze_containers_proto::control::{ContainerPhase, EngineView, Owner, ReadyState, VmPhase};
use doze_display::{Look, Tone};
use doze_order::Order;
use doze_runspec::HostPort;

pub use doze_containers_proto::labels::COMPOSE_PROJECT;

/// A container's state in Doze's words. An asleep container is `asleep` here though Docker sees it running.
#[must_use]
pub fn state_word(phase: ContainerPhase) -> &'static str {
    match phase {
        ContainerPhase::Created => "created",
        ContainerPhase::Running => Look::Awake.word(),
        ContainerPhase::Asleep => Look::Asleep.word(),
        ContainerPhase::Waking => Look::Waking.word(),
        ContainerPhase::Dozing => Look::Dozing.word(),
        ContainerPhase::Exited => "exited",
    }
}

/// The state word of `c`: its phase's, except that one whose program is not ready yet is still `waking`, as the stack
/// that owns it says.
#[must_use]
pub fn state(c: &Container) -> &'static str {
    if crate::restarting::is(c) {
        "restarting"
    } else if is_starting(c) {
        Look::Waking.word()
    } else {
        state_word(phase(c))
    }
}

/// Where `c` is, as a person is told: the engine's phase, but asleep for one that doze put down when nobody used it any
/// more ([`crate::shared::put_down`]). [`docker_state`] keeps to the engine's.
#[must_use]
pub fn phase(c: &Container) -> ContainerPhase {
    match c.phase {
        ContainerPhase::Exited if c.told.rests => ContainerPhase::Asleep,
        p => p,
    }
}

/// Its process runs and the engine is still waiting for its program to be ready.
#[must_use]
pub fn is_starting(c: &Container) -> bool {
    readiness(c) == Some(ReadyState::Starting)
}

/// Its process runs, and its program was not ready in the time it was given: why, as the engine says it.
#[must_use]
pub fn late(c: &Container) -> Option<&str> {
    let ready = c.ready.as_ref()?;
    (readiness(c) == Some(ReadyState::NotReady))
        .then(|| ready.why.as_deref().unwrap_or("not ready"))
}

fn readiness(c: &Container) -> Option<ReadyState> {
    (c.phase == ContainerPhase::Running)
        .then(|| c.ready.as_ref().map(|r| r.state))
        .flatten()
}

/// What Docker says of it (`docker ps`): a sleeping, dozing or waking container is `running` there.
#[must_use]
pub fn docker_state(phase: ContainerPhase) -> &'static str {
    match phase {
        ContainerPhase::Created => "created",
        ContainerPhase::Running
        | ContainerPhase::Asleep
        | ContainerPhase::Waking
        | ContainerPhase::Dozing => "running",
        ContainerPhase::Exited => "exited",
    }
}

/// The mark before its name.
#[must_use]
pub fn mark(c: &Container) -> Mark {
    let look = |l: Look| Mark {
        glyph: l.glyph(),
        tone: l.tone(),
    };
    match phase(c) {
        ContainerPhase::Running if is_starting(c) => look(Look::Waking),
        ContainerPhase::Running if unhealthy(c) || late(c).is_some() => Mark::BANG,
        ContainerPhase::Running => look(Look::Awake),
        ContainerPhase::Asleep => look(Look::Asleep),
        ContainerPhase::Waking => look(Look::Waking),
        ContainerPhase::Dozing => look(Look::Dozing),
        ContainerPhase::Exited if crate::list::Status::of(c) == crate::list::Status::Failed => {
            Mark::CROSS
        }
        ContainerPhase::Created | ContainerPhase::Exited => look(Look::Off),
    }
}

/// Running, and its own health check says it does not work.
#[must_use]
pub fn unhealthy(c: &Container) -> bool {
    c.phase == ContainerPhase::Running && c.health.as_deref() == Some("unhealthy")
}

/// Whether it counts as awake for a command that would stop it (running, dozing or waking).
#[must_use]
pub fn is_awake(c: &Container) -> bool {
    matches!(
        c.phase,
        ContainerPhase::Running | ContainerPhase::Waking | ContainerPhase::Dozing
    )
}

/// A published port: the host's side when it is fixed, the container's, the protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// The host port, when the request names one.
    pub host: Option<u16>,
    /// The container's port.
    pub container: u16,
    /// `tcp` or `udp`.
    pub proto: &'static str,
}

/// The ports its request publishes.
#[must_use]
pub fn ports(c: &Container) -> Vec<Port> {
    c.request
        .ports
        .iter()
        .map(|m| Port {
            host: match m.host_port {
                HostPort::Fixed(p) => Some(p),
                HostPort::Any | HostPort::Range(..) => None,
            },
            container: m.container_port,
            proto: m.protocol.as_str(),
        })
        .collect()
}

/// What a container holds, or held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    /// Not known (stopped, or an engine that does not say).
    Unknown,
    /// What it holds now.
    Now(u64),
    /// What it held as it was put to sleep (the engine's one reading then, `last_memory_bytes`; not a peak); it
    /// holds nothing now. Written in brackets in a terminal's column, in words where there is room.
    Slept(u64),
}

/// What an asleep container's memory figure is ([`Memory::note`]).
pub const SLEPT: &str = "when it slept";

impl Memory {
    /// A container's memory as the list shows it.
    #[must_use]
    pub fn of(c: &Container) -> Memory {
        match c.phase {
            ContainerPhase::Asleep => c.last_memory_bytes.map_or(Memory::Unknown, Memory::Slept),
            ContainerPhase::Running | ContainerPhase::Dozing | ContainerPhase::Waking => {
                c.memory_bytes.map_or(Memory::Unknown, Memory::Now)
            }
            ContainerPhase::Created | ContainerPhase::Exited => Memory::Unknown,
        }
    }

    /// `9 MB`, `[64 MB]`, `-`: a terminal's narrow column.
    #[must_use]
    pub fn text(self) -> String {
        match self {
            Memory::Unknown => "-".into(),
            Memory::Now(b) => held(b),
            Memory::Slept(b) => format!("[{}]", held(b)),
        }
    }

    /// `9 MB`, `9 MB when it slept`, `-`: as the app says it, with room for what an asleep one's figure is
    /// (`[9 MB]` did not say). [`Memory::text`] is the terminal's narrow column.
    #[must_use]
    pub fn words(self) -> String {
        match self.note() {
            Some(note) => format!("{} {note}", self.figure()),
            None => self.figure(),
        }
    }

    /// The figure alone, with no brackets: `9 MB`, `-`.
    #[must_use]
    pub fn figure(self) -> String {
        match self {
            Memory::Unknown => "-".into(),
            Memory::Now(b) | Memory::Slept(b) => held(b),
        }
    }

    /// What the figure is, when it is not what it holds now: `when it slept` (a list's row sets it under the figure).
    #[must_use]
    pub const fn note(self) -> Option<&'static str> {
        match self {
            Memory::Slept(_) => Some(SLEPT),
            Memory::Unknown | Memory::Now(_) => None,
        }
    }

    /// The tone it is written in: what is no longer held is dim.
    #[must_use]
    pub fn tone(self) -> Tone {
        match self {
            Memory::Slept(_) => Tone::Dim,
            Memory::Unknown | Memory::Now(_) => Tone::Text,
        }
    }
}

/// How long it has been in its state: asleep since it slept, created since it was made, stopped since its process
/// ended (`-` from an engine that does not say when: since it started would be another figure), otherwise since it
/// started.
#[must_use]
pub fn age(c: &Container, now_ms: u64) -> String {
    let at = match phase(c) {
        ContainerPhase::Asleep if c.told.rests => c.finished_ms,
        ContainerPhase::Asleep => c.slept_at_ms.or(c.started_ms),
        ContainerPhase::Created => Some(c.created_ms),
        ContainerPhase::Exited => c.finished_ms,
        _ => c.started_ms,
    };
    at.map_or_else(|| "-".into(), |t| span(now_ms.saturating_sub(t)))
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The mark before the name.
    pub mark: Mark,
    /// Its name.
    pub name: String,
    /// `awake`, `asleep`, `exited (1)`.
    pub state: String,
    /// The tone of the state word (the mark's).
    pub tone: Tone,
    /// The image as it was named.
    pub image: String,
    /// How it is reached (`db.containers.doze:5432`, `web.containers.doze`, `+1` for each other port), `-` when
    /// nothing on this machine reaches it ([`crate::address`]).
    pub address: String,
    /// What it holds or held.
    pub memory: Memory,
    /// How long it has been so.
    pub age: String,
    /// What it is part of, said as the live view's headings say it (`shop · compose`, `post · stack`); `None` for
    /// one on its own.
    pub project: Option<String>,
}

/// The list's column titles, in [`Row::cells`]' order.
pub const HEADER: [&str; 8] = [
    "", "NAME", "STATE", "IMAGE", "ADDRESS", "MEM", "IN STATE", "PART OF",
];

impl Row {
    /// The row of `c`, as of `now_ms`; `here`: how far a name gets on this machine.
    #[must_use]
    pub fn of(c: &Container, now_ms: u64, here: Here) -> Row {
        let mark = mark(c);
        Row {
            mark,
            name: c.name.clone(),
            state: if unhealthy(c) {
                "unhealthy".to_owned()
            } else {
                crate::ending::state(c)
            },
            tone: mark.tone,
            image: c.image.clone(),
            address: crate::address::cell(crate::address::of(c, here).as_ref()),
            memory: Memory::of(c),
            age: age(c, now_ms),
            project: GroupKind::of(c).tag(),
        }
    }

    /// The row as cells, under [`HEADER`].
    #[must_use]
    pub fn cells(&self) -> Vec<Line> {
        vec![
            self.mark.line(),
            Line::of(self.name.clone()),
            Line::new().span(self.tone, self.state.clone()),
            Line::of(self.image.clone()),
            Line::of(self.address.clone()),
            Line::new().span(self.memory.tone(), self.memory.text()),
            Line::of(self.age.clone()),
            Line::of(self.project.clone().unwrap_or_else(|| "-".into())),
        ]
    }
}

/// What a group of containers is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKind {
    /// Containers nobody grouped: run by hand.
    OnTheirOwn,
    /// A Compose project, by its label.
    Compose(String),
    /// A stack of a `doze.hcl`.
    Stack(String),
}

impl GroupKind {
    /// The group a container belongs to: its owner, as the engine said it.
    #[must_use]
    pub fn of(c: &Container) -> GroupKind {
        match &c.owner {
            Owner::Compose { project, .. } => GroupKind::Compose(project.clone()),
            Owner::DozeStack { stack, .. } => GroupKind::Stack(stack.clone()),
            Owner::None => GroupKind::OnTheirOwn,
        }
    }

    /// What a container of it is part of, in a word or two: `shop · compose`, `post · stack`; `None` on its own.
    #[must_use]
    pub fn tag(&self) -> Option<String> {
        match self {
            GroupKind::OnTheirOwn => None,
            GroupKind::Compose(n) => Some(format!("{n} · compose")),
            GroupKind::Stack(n) => Some(format!("{n} · stack")),
        }
    }

    /// Its heading: the project's or stack's name, or `on their own`.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            GroupKind::OnTheirOwn => "on their own",
            GroupKind::Compose(n) | GroupKind::Stack(n) => n,
        }
    }
}

/// The name of a container's stack or Compose project, as the engine said it; `None` for one on its own.
fn owner_name(c: &Container) -> Option<&str> {
    match &c.owner {
        Owner::DozeStack { stack, .. } => Some(stack),
        Owner::Compose { project, .. } => Some(project),
        Owner::None => None,
    }
}

/// The containers in the list's order (by project, then by name), without the stopped ones unless `all` (one that is
/// about to be started again is not stopped); and how many were left out.
#[must_use]
pub fn listed(mut items: Vec<Container>, all: bool) -> (Vec<Container>, usize) {
    let before = items.len();
    if !all {
        items.retain(|c| {
            let down = matches!(phase(c), ContainerPhase::Exited | ContainerPhase::Created);
            !down || crate::restarting::is(c)
        });
    }
    items.order_by(|a, b| {
        owner_name(a)
            .cmp(&owner_name(b))
            .then_with(|| doze_display::natural_cmp(&a.name, &b.name))
    });
    let hidden = before - items.len();
    (items, hidden)
}

/// The containers by group: on their own first, then each project or stack by name.
#[must_use]
pub fn groups(items: &[Container]) -> Vec<(GroupKind, Vec<&Container>)> {
    let mut out: Vec<(GroupKind, Vec<&Container>)> = Vec::new();
    for c in items {
        let kind = GroupKind::of(c);
        match out.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, members)) => members.push(c),
            None => out.push((kind, vec![c])),
        }
    }
    out.order_by(|a, b| a.0.cmp(&b.0));
    out
}

/// What the lines under the list are said about.
#[derive(Debug, Clone, Copy)]
pub struct Under<'a> {
    /// The engine, when it answered.
    pub engine: Option<&'a EngineView>,
    /// Docker's side, when it was looked at (for an empty list).
    pub docker: Option<&'a Docker>,
    /// Stopped containers left out of the list.
    pub hidden: usize,
    /// How many of those had failed.
    pub failed: usize,
    /// Now, in milliseconds since the epoch.
    pub now_ms: u64,
    /// The system.
    pub os: Os,
    /// How the program was typed.
    pub inv: &'a Invocation,
}

/// `3 containers · 2 awake · 1 stopped`: how many, then [`crate::list::counts`], the words `top` counts in.
fn counts(items: &[Container]) -> String {
    let mut parts = vec![count(items.len(), "container", "containers")];
    parts.extend(crate::list::counts(items));
    parts.join(" · ")
}

/// `engine · asleep · 7.9 MB · port 5432 is still held: a connection wakes pg (usually 0.7 s)`: what the machine
/// pays while everything sleeps, and what brings it back.
fn asleep_line(items: &[Container], e: &EngineView) -> Line {
    let mut l = Line::of("engine ").then(engine::state(e.vm));
    if let Some(b) = e.daemon_bytes {
        l = l.text(format!(" · {}", bytes(b)));
    }
    let held: Vec<(u16, &str)> = items
        .iter()
        .filter(|c| c.phase == ContainerPhase::Asleep)
        .flat_map(|c| {
            ports(c)
                .into_iter()
                .filter_map(|p| p.host)
                .map(|p| (p, c.name.as_str()))
        })
        .collect();
    let usually = e
        .connect_wakes_in_ms
        .map(|ms| format!(" (usually {})", seconds(ms)))
        .unwrap_or_default();
    match held.as_slice() {
        [] => l,
        [(port, name)] => l.text(format!(
            " · port {port} is still held: a connection wakes {name}{usually}"
        )),
        many => l.text(format!(
            " · {} ports are still held: a connection wakes its container{usually}",
            many.len()
        )),
    }
}

/// The lines under the list: the counts, the stopped ones left out, the engine while everything sleeps, the last
/// wake while it is fresh; under an empty list, the engine and what to do next.
#[must_use]
pub fn under(items: &[Container], u: &Under<'_>) -> Vec<Line> {
    let mut out = Vec::new();
    if items.is_empty() {
        let mut first = Line::of(count(0, "container", "containers"));
        if let Some(e) = u.engine {
            first = first.text(" · engine ").then(engine::state(e.vm));
            if u.os == Os::Linux {
                first = first.dim(" (Linux runs containers directly: no VM, nothing to wake)");
            }
        }
        out.push(first);
    } else {
        out.push(Line::of(counts(items)));
    }
    if u.hidden > 0 {
        let failed = match u.failed {
            0 => String::new(),
            n => format!(" ({n} failed)"),
        };
        out.push(
            Line::of(format!(
                "{} not shown{failed}: ",
                count(u.hidden, "stopped container", "stopped containers")
            ))
            .cool(u.inv.cmd("-a")),
        );
    }
    if items.is_empty() && u.hidden == 0 {
        if let Some(d) = u.docker {
            out.extend(d.first_steps(u.os, u.inv));
        }
        return out;
    }
    let Some(e) = u.engine else {
        return out;
    };
    if e.vm == VmPhase::Asleep && items.iter().any(|c| c.phase == ContainerPhase::Asleep) {
        out.push(asleep_line(items, e));
    }
    if let Some(shown) =
        wake::latest(e.last_wake.as_ref(), items).filter(|s| wake::fresh(s.wake, u.now_ms))
    {
        out.push(last_line(&shown, items, u.inv));
        if let (Some(c), Some(again)) = (shown.woken, wake::sleeps_again(&shown, items)) {
            out.push(Line::of(format!("{} {again}", c.name)));
        }
    }
    out
}

fn last_line(shown: &wake::Shown<'_>, items: &[Container], inv: &Invocation) -> Line {
    Line::new()
        .dim("last   ")
        .then(wake::line(shown, items, inv, false))
}

#[cfg(test)]
#[path = "container_tests.rs"]
pub(crate) mod tests;
