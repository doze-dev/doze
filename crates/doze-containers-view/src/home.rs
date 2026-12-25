//! Home's Containers section (storyboard app-01 to app-04): the containers outside every stack, one row for each
//! Compose project and one for each container run on its own, in the grammar of a stack's row (mark, what runs,
//! memory, what it is made of, where it is reached, since when), so that stacks and containers read as peers.
//! A container of a stack is the stack's: it is not listed here.

use crate::Container;
use crate::Here;
use crate::address;
use crate::container::{self, GroupKind};
use crate::format::{bytes, count, held, span, tilde};
use crate::invocation::Invocation;
use crate::text::{Line, Mark};
use doze_containers_proto::control::{ContainerPhase, EngineView, VmPhase};
use doze_display::{Look, Tone};
use doze_order::Order;

pub use doze_containers_proto::labels::COMPOSE_DIR;
/// What a row says when everything in it sleeps: the words a sleeping stack's row says, in its tone (cool).
pub const ALL_ASLEEP: &str = "asleep · wakes on use";

/// One row of Home's Containers section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeRow {
    /// A Compose project, or a container on its own.
    pub kind: GroupKind,
    /// The project's name, or the container's.
    pub name: String,
    /// `compose · ~/code/blog`, `on its own`.
    pub sub: String,
    /// The mark before the name: awake if anything in it is.
    pub mark: Mark,
    /// `2 awake · 1 asleep`, `awake`, `asleep · wakes on use`.
    pub running: Line,
    /// `178 MB`, or `0 MB now · 178 MB last time` while all of it sleeps; empty when nothing is known.
    pub memory: String,
    /// `3 containers`, or the image of a container on its own.
    pub made_of: String,
    /// How each of its containers is reached (`db.containers.doze:5432`, [`crate::address`]); a surface shows the
    /// first and how many more.
    pub addresses: Vec<String>,
    /// `up 41m`, or `never up`.
    pub last: String,
}

fn n(members: &[&Container], phase: ContainerPhase) -> usize {
    members.iter().filter(|c| c.phase == phase).count()
}

fn failed(c: &Container) -> bool {
    c.phase == ContainerPhase::Exited && c.exit_code.unwrap_or(0) != 0
}

fn mark(members: &[&Container]) -> Mark {
    let look = |l: Look| Mark {
        glyph: l.glyph(),
        tone: l.tone(),
    };
    let any = |phase| n(members, phase) > 0;
    if any(ContainerPhase::Running) {
        look(Look::Awake)
    } else if any(ContainerPhase::Waking) {
        look(Look::Waking)
    } else if any(ContainerPhase::Dozing) {
        look(Look::Dozing)
    } else if any(ContainerPhase::Asleep) {
        look(Look::Asleep)
    } else if members.iter().any(|c| failed(c)) {
        Mark::CROSS
    } else {
        look(Look::Off)
    }
}

/// What runs, in a stack row's words: each state with its count, the awake ones first; one container says its
/// state alone.
fn running(members: &[&Container]) -> Line {
    let stopped = n(members, ContainerPhase::Exited) + n(members, ContainerPhase::Created);
    if n(members, ContainerPhase::Asleep) + stopped == members.len()
        && n(members, ContainerPhase::Asleep) > 0
        && stopped == 0
    {
        return Line::new().span(Tone::Cool, ALL_ASLEEP);
    }
    if let [one] = members {
        let m = container::mark(one);
        return Line::new().span(m.tone, crate::ending::state(one));
    }
    let mut parts: Vec<(Tone, String)> = Vec::new();
    for (phase, look) in [
        (ContainerPhase::Running, Look::Awake),
        (ContainerPhase::Waking, Look::Waking),
        (ContainerPhase::Dozing, Look::Dozing),
        (ContainerPhase::Asleep, Look::Asleep),
    ] {
        // One whose program is not ready yet is waking still.
        let starting = members.iter().filter(|c| container::is_starting(c)).count();
        let k = match phase {
            ContainerPhase::Running => n(members, phase).saturating_sub(starting),
            ContainerPhase::Waking => n(members, phase) + starting,
            _ => n(members, phase),
        };
        if k > 0 {
            parts.push((look.tone(), format!("{k} {}", look.word())));
        }
    }
    if stopped > 0 {
        parts.push((Tone::Dim, format!("{stopped} stopped")));
    }
    let mut line = Line::new();
    for (i, (tone, text)) in parts.into_iter().enumerate() {
        if i > 0 {
            line = line.dim(" · ");
        }
        line = line.span(tone, text);
    }
    line
}

/// What it holds now; while all of it sleeps, nothing now and what it held.
fn memory(members: &[&Container]) -> String {
    let now: Vec<u64> = members
        .iter()
        .filter(|c| container::is_awake(c))
        .filter_map(|c| c.memory_bytes)
        .collect();
    if !now.is_empty() {
        return held(now.iter().sum());
    }
    let last: u64 = members
        .iter()
        .filter(|c| c.phase == ContainerPhase::Asleep)
        .filter_map(|c| c.last_memory_bytes)
        .sum();
    if last > 0 {
        format!("0 MB now · {} last time", held(last))
    } else {
        String::new()
    }
}

fn last(members: &[&Container], now_ms: u64) -> String {
    members
        .iter()
        .filter(|c| !matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created))
        .filter_map(|c| c.started_ms)
        .min()
        .map_or_else(
            || "never up".to_owned(),
            |t| format!("up {}", span(now_ms.saturating_sub(t))),
        )
}

fn row(kind: GroupKind, members: &[&Container], now_ms: u64, at: At<'_>) -> HomeRow {
    let At { home, here } = at;
    let (name, sub, made_of) = match (&kind, members) {
        (GroupKind::Compose(project), _) => {
            let dir = members
                .iter()
                .find_map(|c| c.request.labels.get(COMPOSE_DIR))
                .map(|d| format!(" · {}", tilde(d, home)))
                .unwrap_or_default();
            (
                project.clone(),
                format!("compose{dir}"),
                count(members.len(), "container", "containers"),
            )
        }
        (_, [one]) => (one.name.clone(), "on its own".to_owned(), one.image.clone()),
        _ => (
            kind.label().to_owned(),
            String::new(),
            count(members.len(), "container", "containers"),
        ),
    };
    HomeRow {
        kind,
        name,
        sub,
        mark: mark(members),
        running: running(members),
        memory: memory(members),
        made_of,
        addresses: members
            .iter()
            .filter_map(|c| address::of(c, here))
            .map(|a| a.shown)
            .collect(),
        last: last(members, now_ms),
    }
}

/// Whether a container is outside every stack: what Home's Containers section lists.
#[must_use]
pub fn outside(c: &Container) -> bool {
    !matches!(GroupKind::of(c), GroupKind::Stack(_))
}

/// Where Home's rows are said from.
#[derive(Debug, Clone, Copy, Default)]
pub struct At<'a> {
    /// The person's home folder, written `~` in a project's path.
    pub home: Option<&'a str>,
    /// How far a name gets on this machine.
    pub here: Here,
}

/// The section's rows: each Compose project by name, then each container on its own by name.
#[must_use]
pub fn rows(items: &[Container], now_ms: u64, at: At<'_>) -> Vec<HomeRow> {
    let mut out = Vec::new();
    let mut alone: Vec<&Container> = Vec::new();
    for (kind, members) in container::groups(items) {
        match kind {
            GroupKind::Stack(_) => {}
            GroupKind::OnTheirOwn => alone = members,
            GroupKind::Compose(_) => out.push(row(kind, &members, now_ms, at)),
        }
    }
    alone.order_by(|a, b| a.name.cmp(&b.name));
    out.extend(
        alone
            .into_iter()
            .map(|c| row(GroupKind::OnTheirOwn, &[c], now_ms, at)),
    );
    out
}

/// Home's count of them, beside the stacks' (`4 containers outside stacks · 3 awake`, `… · none awake`); nothing
/// when there are none.
#[must_use]
pub fn counts(items: &[Container]) -> Option<String> {
    let ours: Vec<&Container> = items.iter().filter(|c| outside(c)).collect();
    if ours.is_empty() {
        return None;
    }
    let awake = crate::list::awake(ours.iter().copied());
    Some(format!(
        "{} outside stacks · {} awake",
        count(ours.len(), "container", "containers"),
        if awake == 0 {
            "none".to_owned()
        } else {
            awake.to_string()
        }
    ))
}

/// What a stack's "Made of" says of its containers, after its modules and apps: `1 container`; nothing for none.
#[must_use]
pub fn made_of(items: &[Container], stack: &str) -> Option<String> {
    let k = items
        .iter()
        .filter(|c| GroupKind::of(c) == GroupKind::Stack(stack.to_owned()))
        .count();
    (k > 0).then(|| count(k, "container", "containers"))
}

/// The first container a person is offered to run, after the program (`dzc run …`, `doze containers run …`): one
/// container, removed when it stops.
pub const FIRST_RUN: &str = "run --rm -p 8080:80 nginx";

/// The command the day-one card offers to copy, as typed through `inv`'s front door: nothing but Doze (or
/// doze-containers) is needed for it.
#[must_use]
pub fn first_command(inv: &Invocation) -> String {
    inv.cmd(FIRST_RUN)
}

/// [`first_command`] inside Doze, for the app's day-one card.
pub const FIRST_COMMAND: &str = "doze containers run --rm -p 8080:80 nginx";

/// What the engine costs while nothing runs: `the engine is asleep, 7.9 MB`. Without an engine that answers,
/// only that it sleeps until used.
fn resting(engine: Option<&EngineView>) -> String {
    match engine {
        Some(e) if e.vm == VmPhase::Asleep => match e.daemon_bytes {
            Some(b) => format!("the engine is asleep, {}", bytes(b)),
            None => "the engine is asleep".to_owned(),
        },
        Some(e) => format!("the engine is {}", crate::engine::state_word(e.vm)),
        None => "the engine sleeps until you run one".to_owned(),
    }
}

/// The one quiet line Home shows in place of the section while no container exists outside a stack: `none yet ·
/// the engine is asleep, 7.9 MB`. Never greyed out, never "create your first".
#[must_use]
pub fn quiet(engine: Option<&EngineView>) -> String {
    format!("none yet · {}", resting(engine))
}

/// The sentence of the day-one card: `Any image, with nothing else to install. The engine is asleep and
/// costs 7.9 MB until you run one.`
#[must_use]
pub fn day_one(engine: Option<&EngineView>) -> String {
    let cost = match engine {
        Some(e) if e.vm == VmPhase::Asleep => match e.daemon_bytes {
            Some(b) => format!(
                "The engine is asleep and costs {} until you run one.",
                bytes(b)
            ),
            None => "The engine is asleep until you run one.".to_owned(),
        },
        _ => "The engine sleeps until you run one.".to_owned(),
    };
    format!("Any image, with nothing else to install. {cost}")
}

/// The image Home's invitation runs. It is named after itself: a container run without `--name` gets a made-up
/// one (`happy_kare`), and the invitation promises the address it will have.
pub const INVITE_IMAGE: &str = "nginx";

/// Home's invitation while no container exists, before the command it offers and the address that gets.
pub const INVITE: &str = "None yet. Run any image and it gets a name:";
/// [`INVITE`] where names do not work.
pub const INVITE_PORTS: &str = "None yet. Run any image:";

/// Said at the foot when a command was copied (Home's invitation, the Containers screen's day-one card).
pub const COPIED_COMMAND: &str = "copied the command to the clipboard";

/// Said at the foot when Set up was pressed: the engine's job is being installed, as at the app's start.
pub const SETTING_UP: &str = "setting the engine up for this Doze home";

/// The engine's state (Home's header, the Containers screen's corner) while nothing answers and there is no socket: no
/// engine is set up for this Doze home.
pub const NOT_SET_UP: &str = "not set up";
/// The engine's state while it is set up and its daemon is not running (which costs nothing).
pub const NOT_RUNNING: &str = "not running";
/// Beside [`NOT_RUNNING`], and under the Containers screen's corner: what starts it.
pub const STARTS_ON_RUN: &str = "starts when a container is run";
/// The engine's state while nothing answers and it was uninstalled on purpose (`doze containers uninstall`, `dzc
/// uninstall`): said in place of [`NOT_SET_UP`], with [`removed_on`] beside it. Set up puts it back.
pub const UNINSTALLED: &str = "uninstalled";

/// Beside [`UNINSTALLED`]: the day it was removed, as the commands say it (`you removed it on 2026-12-11`).
#[must_use]
pub fn removed_on(day: &str) -> String {
    format!("you removed it on {day}")
}

/// The port the invitation publishes where names do not work, and the image's own.
const INVITE_PORT: (u16, u16) = (8080, 80);

/// The command Home's invitation offers to copy, through `inv`'s front door: `doze containers run --name nginx nginx`,
/// with a published port where a name would reach nothing.
#[must_use]
pub fn invite_command(inv: &Invocation, here: Here) -> String {
    let port = if here.named() {
        String::new()
    } else {
        format!("-p {}:{} ", INVITE_PORT.0, INVITE_PORT.1)
    };
    inv.cmd(&format!("run --name {INVITE_IMAGE} {port}{INVITE_IMAGE}"))
}

/// The address [`invite_command`]'s container will have, as the listing will show it (`nginx.containers.doze`):
/// [`address::of`] over the container it makes. `here`: how far a name gets on this machine.
#[must_use]
pub fn invite_address(here: Here) -> Option<String> {
    let c = Container::from(doze_containers_proto::control::ContainerView {
        owner: Default::default(),
        id: String::new(),
        name: INVITE_IMAGE.to_owned(),
        image: INVITE_IMAGE.to_owned(),
        image_digest: format!("sha256:{}", "0".repeat(64)).parse().ok()?,
        phase: ContainerPhase::Created,
        exit_code: None,
        oom: None,
        health: None,
        stack: None,
        hostname: Some(crate::names::own(INVITE_IMAGE)),
        names: Vec::new(),
        created_ms: 0,
        started_ms: None,
        request: doze_runspec::ContainerRequest {
            ports: (!here.named())
                .then_some(doze_runspec::PortMapping {
                    host_ip: None,
                    host_port: doze_runspec::HostPort::Fixed(INVITE_PORT.0),
                    container_port: INVITE_PORT.1,
                    protocol: doze_runspec::Protocol::Tcp,
                })
                .into_iter()
                .collect(),
            ..Default::default()
        },
        sleep: doze_containers_proto::control::Sleep::Default,
        slept_at_ms: None,
        last_memory_bytes: None,
        wakes: 0,
        memory_bytes: None,
        last_wake: None,
        idle_since_ms: None,
        connections: None,
        waking_for: None,
        stopped_by: None,
        finished_ms: None,
        killed_after_secs: None,
        listening: None,
        loopback_only: None,
        ready: None,
    });
    address::of(&c, here).map(|a| a.shown)
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
