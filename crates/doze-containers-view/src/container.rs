//! A container as every surface shows it: its mark and state word (doze-display's, so it reads like a module), its
//! address, its memory (in brackets what it held when it fell asleep), how long it has been so, its project; the
//! list's order, groups and the lines under it.

use crate::docker::Docker;
use crate::engine;
use crate::format::{bytes, count, held, seconds, span};
use crate::invocation::{Invocation, Os};
use crate::text::{Line, Mark};
use crate::wake;
use doze_containers_proto::control::{ContainerPhase, ContainerView, EngineView, VmPhase};
use doze_display::{Look, Tone};
use doze_runspec::HostPort;

/// Docker Compose's label for a container's project.
pub const COMPOSE_PROJECT: &str = "com.docker.compose.project";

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
pub fn mark(c: &ContainerView) -> Mark {
    let look = |l: Look| Mark {
        glyph: l.glyph(),
        tone: l.tone(),
    };
    match c.phase {
        ContainerPhase::Running => look(Look::Awake),
        ContainerPhase::Asleep => look(Look::Asleep),
        ContainerPhase::Waking => look(Look::Waking),
        ContainerPhase::Dozing => look(Look::Dozing),
        ContainerPhase::Exited if c.exit_code.unwrap_or(0) != 0 => Mark::CROSS,
        ContainerPhase::Created | ContainerPhase::Exited => look(Look::Off),
    }
}

/// Whether it counts as awake for a command that would stop it (running, dozing or waking).
#[must_use]
pub fn is_awake(c: &ContainerView) -> bool {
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
pub fn ports(c: &ContainerView) -> Vec<Port> {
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

/// Where it is reached: its `.doze` name when it has one (a stack's container, or one the engine named for its
/// published ports, `web.containers.doze`), else its published ports (`8080→80`).
#[must_use]
pub fn address(c: &ContainerView) -> String {
    if let Some(h) = &c.hostname {
        return h.clone();
    }
    let ps: Vec<String> = ports(c)
        .iter()
        .map(|p| match p.host {
            Some(h) => format!("{h}→{}", p.container),
            None => format!("→{}", p.container),
        })
        .collect();
    if ps.is_empty() {
        "-".into()
    } else {
        ps.join(", ")
    }
}

/// What a container holds, or held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    /// Not known (stopped, or an engine that does not say).
    Unknown,
    /// What it holds now.
    Now(u64),
    /// What it held when it fell asleep; it holds nothing now. Written in brackets.
    Slept(u64),
}

impl Memory {
    /// A container's memory as the list shows it.
    #[must_use]
    pub fn of(c: &ContainerView) -> Memory {
        match c.phase {
            ContainerPhase::Asleep => c.last_memory_bytes.map_or(Memory::Unknown, Memory::Slept),
            ContainerPhase::Running | ContainerPhase::Dozing | ContainerPhase::Waking => {
                c.memory_bytes.map_or(Memory::Unknown, Memory::Now)
            }
            ContainerPhase::Created | ContainerPhase::Exited => Memory::Unknown,
        }
    }

    /// `9 MB`, `[64 MB]`, `-`.
    #[must_use]
    pub fn text(self) -> String {
        match self {
            Memory::Unknown => "-".into(),
            Memory::Now(b) => held(b),
            Memory::Slept(b) => format!("[{}]", held(b)),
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

/// How long it has been in its state: asleep since it slept, created since it was made, otherwise since it started.
#[must_use]
pub fn age(c: &ContainerView, now_ms: u64) -> String {
    let at = match c.phase {
        ContainerPhase::Asleep => c.slept_at_ms.or(c.started_ms),
        ContainerPhase::Created => Some(c.created_ms),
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
    /// Ports, or its name in a stack.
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
    "", "NAME", "STATE", "IMAGE", "ADDRESS", "MEM", "FOR", "PROJECT",
];

impl Row {
    /// The row of `c`, as of `now_ms`.
    #[must_use]
    pub fn of(c: &ContainerView, now_ms: u64) -> Row {
        let mark = mark(c);
        Row {
            mark,
            name: c.name.clone(),
            state: crate::ending::state(c),
            tone: mark.tone,
            image: c.image.clone(),
            address: address(c),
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
    /// The group a container belongs to.
    #[must_use]
    pub fn of(c: &ContainerView) -> GroupKind {
        if let Some(project) = c.request.labels.get(COMPOSE_PROJECT) {
            return GroupKind::Compose(project.clone());
        }
        match &c.stack {
            Some(s) => GroupKind::Stack(s.clone()),
            None => GroupKind::OnTheirOwn,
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

/// The containers in the list's order (by project, then by name), without the stopped ones unless `all`; and how
/// many were left out.
#[must_use]
pub fn listed(mut items: Vec<ContainerView>, all: bool) -> (Vec<ContainerView>, usize) {
    let before = items.len();
    if !all {
        items.retain(|c| !matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created));
    }
    items.sort_by(|a, b| a.stack.cmp(&b.stack).then_with(|| a.name.cmp(&b.name)));
    let hidden = before - items.len();
    (items, hidden)
}

/// The containers by group: on their own first, then each project or stack by name.
#[must_use]
pub fn groups(items: &[ContainerView]) -> Vec<(GroupKind, Vec<&ContainerView>)> {
    let mut out: Vec<(GroupKind, Vec<&ContainerView>)> = Vec::new();
    for c in items {
        let kind = GroupKind::of(c);
        match out.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, members)) => members.push(c),
            None => out.push((kind, vec![c])),
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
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
    /// Now, in milliseconds since the epoch.
    pub now_ms: u64,
    /// The system.
    pub os: Os,
    /// How the program was typed.
    pub inv: &'a Invocation,
}

fn counts(items: &[ContainerView]) -> String {
    let n = |phase: ContainerPhase| items.iter().filter(|c| c.phase == phase).count();
    let mut parts = vec![
        count(items.len(), "container", "containers"),
        format!("{} awake", n(ContainerPhase::Running)),
    ];
    for phase in [
        ContainerPhase::Waking,
        ContainerPhase::Dozing,
        ContainerPhase::Asleep,
        ContainerPhase::Exited,
        ContainerPhase::Created,
    ] {
        if n(phase) > 0 {
            parts.push(format!("{} {}", n(phase), state_word(phase)));
        }
    }
    parts.join(" · ")
}

/// `engine · asleep · 7.9 MB · port 5432 is still held: a connection wakes pg (usually 0.7 s)`: what the machine
/// pays while everything sleeps, and what brings it back.
fn asleep_line(items: &[ContainerView], e: &EngineView) -> Line {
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
/// wake while it is fresh; under an empty list, the engine, docker and what to do next.
#[must_use]
pub fn under(items: &[ContainerView], u: &Under<'_>) -> Vec<Line> {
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
        out.push(
            Line::of(format!(
                "{} not shown: ",
                count(u.hidden, "stopped container", "stopped containers")
            ))
            .cool(u.inv.cmd("-a")),
        );
    }
    if items.is_empty() && u.hidden == 0 {
        if let Some(d) = u.docker {
            if d.cli.is_none() || d.pointed() == crate::docker::Pointed::No {
                out.push(Line::new().dim("docker   ").text(d.first_line()));
            }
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

fn last_line(shown: &wake::Shown<'_>, items: &[ContainerView], inv: &Invocation) -> Line {
    Line::new()
        .dim("last   ")
        .then(wake::line(shown, items, inv, false))
}

#[cfg(test)]
#[path = "container_tests.rs"]
pub(crate) mod tests;
