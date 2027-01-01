//! The Containers tab's list: each container's row with the reason beside its state word, the
//! groups with what each is, the summary over the list, and whether a container's switch is on.

use crate::Container;
use crate::Here;
use crate::container::{self, GroupKind, Row};
use crate::format::{clock, count, held, span, tilde, took};
use crate::home::COMPOSE_DIR;
use crate::invocation::Invocation;
use crate::secrets::masked_text;
use crate::text::Line;
use crate::{wake, who};
use doze_containers_proto::control::{ContainerPhase, EngineView, Sleep, VmPhase};
use doze_display::Tone;
use doze_order::Order;

/// Why a container is in its state, or what changes it (`ended after 10 s` for a stop that needed SIGKILL): `sleeps in 4:12`, `2 connections`, `wakes on a
/// connection`, `listens on loopback only`, `frozen · wakes at once`, `a connection is waiting`, `woken by a connection · 702 ms` (for
/// [`wake::JUST_WOKE_MS`] after it), `cannot wake: the engine is down`, `by docker stop`, `exit code 1`. Nothing
/// when there is nothing true to say. A countdown is said only from the engine's own `idle_since_ms`; without it
/// the rule is said (`sleeps after 5m idle`), and a connection count only when the engine counts them.
#[must_use]
pub fn reason(c: &Container, engine: Option<&EngineView>, now_ms: u64) -> Option<String> {
    match crate::container::phase(c) {
        ContainerPhase::Asleep if c.told.rests => {
            Some("starts with the next project that uses it".to_owned())
        }
        ContainerPhase::Asleep => Some(
            if engine.is_some_and(|e| e.vm == VmPhase::Failed) {
                "cannot wake: the engine is down"
            } else if crate::address::of(c, crate::Here::Fronted).is_none() {
                "wakes on use"
            } else {
                "wakes on a connection"
            }
            .to_owned(),
        ),
        ContainerPhase::Dozing => Some("frozen · wakes at once".to_owned()),
        ContainerPhase::Running if crate::container::is_starting(c) => {
            let probe = c.ready.as_ref().map(|r| masked_text(&r.probe));
            probe.map(|probe| format!("waiting for {probe}"))
        }
        ContainerPhase::Running if crate::container::late(c).is_some() => {
            crate::container::late(c).map(masked_text)
        }
        ContainerPhase::Running => just_woke(c, now_ms).or_else(|| awake_reason(c, now_ms)),
        ContainerPhase::Exited => {
            let by = who::stopped_by(c, &Invocation::DOZE).or_else(|| {
                c.exit_code
                    .filter(|code| *code != 0)
                    .map(|code| format!("exit code {code}"))
            });
            // A stop that needed SIGKILL says so in the room the column has; who asked is on its page.
            crate::ending::forced_note(c).or(by)
        }
        ContainerPhase::Created => Some("never started".to_owned()),
        ContainerPhase::Waking => who::waking_for(c),
    }
}

/// `woken by a connection · 702 ms`: the whole wait of its last wake, for a few seconds after it.
fn just_woke(c: &Container, now_ms: u64) -> Option<String> {
    let w = c.last_wake.as_ref()?;
    if now_ms.saturating_sub(w.at_ms) >= wake::JUST_WOKE_MS {
        return None;
    }
    Some(format!(
        "woken by {} · {}",
        wake::short(w, c, &[], &Invocation::DOZE),
        took(w.took_ms)
    ))
}

fn awake_reason(c: &Container, now_ms: u64) -> Option<String> {
    if let Some(n) = c.connections.filter(|n| *n > 0) {
        return Some(count(n as usize, "connection", "connections"));
    }
    if crate::loopback::alone(c) {
        return Some(crate::loopback::REASON.to_owned());
    }
    let Sleep::After(secs) = c.sleep else {
        return None;
    };
    let rule_ms = u64::from(secs) * 1000;
    Some(match c.idle_since_ms {
        Some(since) => format!(
            "{SLEEPS_IN}{}",
            clock((since + rule_ms).saturating_sub(now_ms))
        ),
        None => format!("sleeps after {} idle", span(rule_ms)),
    })
}

/// Whether its switch is on: a sleeping container's stays on, because asleep is not off.
#[must_use]
pub fn switch_on(c: &Container) -> bool {
    !matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited)
}

/// One row of the tab's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    /// The list's row, as every surface has it, with its address ([`crate::address`]).
    pub row: Row,
    /// What stands beside the state word, if anything.
    pub reason: Option<String>,
    /// Whether the switch is on.
    pub on: bool,
}

/// One group of the tab's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// What it is.
    pub kind: GroupKind,
    /// `blog`, `market`, `On their own`.
    pub title: String,
    /// `compose · ~/code/blog`, `a stack · also on its own tab`; empty for the rest.
    pub sub: String,
    /// Its containers, by name.
    pub rows: Vec<ListRow>,
}

/// [`reason`] of `c` among `all` the containers: when a neighbour keeps it awake past its own idle time, that is said
/// in place of a countdown that ends in nothing ([`crate::held`]).
#[must_use]
pub fn reason_among(
    c: &Container,
    all: &[Container],
    engine: Option<&EngineView>,
    now_ms: u64,
) -> Option<String> {
    let own = reason(c, engine, now_ms);
    match &own {
        Some(said) if said.starts_with(SLEEPS_IN) => crate::held::awake_by(c, all, now_ms).or(own),
        _ => own,
    }
}

/// Whether what is said of `c` counts seconds down to its sleep: it changes with time alone until then.
#[must_use]
pub fn counts_down(
    c: &Container,
    all: &[Container],
    engine: Option<&EngineView>,
    now_ms: u64,
) -> bool {
    let left = |said: String| Some(said.strip_prefix(SLEEPS_IN)? != "0:00");
    reason_among(c, all, engine, now_ms)
        .and_then(left)
        .unwrap_or(false)
}

/// How a countdown to sleep begins.
const SLEEPS_IN: &str = "sleeps in ";

fn list_row(
    c: &Container,
    all: &[Container],
    engine: Option<&EngineView>,
    now_ms: u64,
    here: Here,
) -> ListRow {
    ListRow {
        row: Row::of(c, now_ms, here),
        reason: reason_among(c, all, engine, now_ms),
        on: switch_on(c),
    }
}

/// A group's title in the list: its project's or stack's name, `On their own` for the rest. A container's page names
/// the group it is listed under with it.
#[must_use]
pub fn group_title(kind: &GroupKind) -> String {
    match kind {
        GroupKind::OnTheirOwn => "On their own".to_owned(),
        GroupKind::Stack(name) | GroupKind::Compose(name) => name.clone(),
    }
}

/// The list's groups: Compose projects by name, then stacks by name, then the containers on their own. Stopped
/// containers are left out unless `all`. `at` is the person's home folder and whether the front door is held.
#[must_use]
pub fn groups(
    items: &[Container],
    engine: Option<&EngineView>,
    all: bool,
    now_ms: u64,
    at: crate::home::At<'_>,
) -> Vec<Group> {
    let home = at.home;
    let (shown, _) = container::listed(items.to_vec(), all);
    let mut out: Vec<Group> = container::groups(&shown)
        .into_iter()
        .map(|(kind, mut members)| {
            members.order_by(|a, b| doze_display::natural_cmp(&a.name, &b.name));
            let title = group_title(&kind);
            let sub = match &kind {
                GroupKind::OnTheirOwn => String::new(),
                GroupKind::Stack(_) => "a stack · also on its own tab".to_owned(),
                GroupKind::Compose(_) => members
                    .iter()
                    .find_map(|c| c.request.labels.get(COMPOSE_DIR))
                    .map_or_else(
                        || "compose".to_owned(),
                        |d| format!("compose · {}", tilde(d, home)),
                    ),
            };
            Group {
                kind,
                title,
                sub,
                rows: members
                    .iter()
                    .map(|c| list_row(c, items, engine, now_ms, at.here))
                    .collect(),
            }
        })
        .collect();
    // `GroupKind` orders the lone ones first (the terminal's order); the tab ends with them.
    out.order_by_key(|g| g.kind == GroupKind::OnTheirOwn);
    out
}

/// How many of them count as awake in every count (Home's, the list's, `top`'s): those under [`Status::Awake`].
pub fn awake<'a>(items: impl IntoIterator<Item = &'a Container>) -> usize {
    items
        .into_iter()
        .filter(|c| Status::of(c) == Status::Awake)
        .count()
}

/// `4 awake`, `1 dozing`, `1 asleep`, `1 stopped`, `1 failed`: how many containers count under each of [`statuses`],
/// those with none left out (awake is always said), as the terminal says it: in the live view's line and under the
/// list. The dozing ones are by themselves there, since they still hold memory and a sleeping one holds none.
#[must_use]
pub fn counts(items: &[Container]) -> Vec<String> {
    let dozing = items.iter().filter(|c| is_dozing(c)).count();
    let mut by = statuses(items);
    for (_, n) in by.iter_mut().filter(|(s, _)| *s == Status::Asleep) {
        *n = n.saturating_sub(dozing);
    }
    let mut out = counts_said(&by);
    if dozing > 0 {
        // After the awake ones, which are always said.
        out.insert(1.min(out.len()), format!("{dozing} dozing"));
    }
    out
}

/// Whether it is frozen in memory: idle, and awake again at once.
#[must_use]
pub fn is_dozing(c: &Container) -> bool {
    container::phase(c) == ContainerPhase::Dozing
}

/// How many count under each of the list head's filters, in its words: `4 awake`, `2 asleep`. The app's, whose filters
/// have the dozing under asleep; it counts containers that the engine does not hold too.
#[must_use]
pub fn counts_said(by: &[(Status, usize)]) -> Vec<String> {
    Status::ALL
        .into_iter()
        .filter_map(|s| {
            let n = by.iter().find(|(x, _)| *x == s).map_or(0, |(_, n)| *n);
            (n > 0 || s == Status::Awake).then(|| format!("{n} {}", s.word().to_lowercase()))
        })
        .collect()
}

/// The list's status filters (the app's list head): which of four a container counts under. Waking counts as awake
/// and dozing (frozen while idle) as asleep; a stopped container that ended badly (a crash, a kill, out of memory, or
/// any code but 0 by itself) is failed, and one that ended well, was stopped by someone, or never ran is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Awake,
    Asleep,
    Stopped,
    Failed,
}

impl Status {
    /// The four, in the list head's order.
    pub const ALL: [Status; 4] = [
        Status::Awake,
        Status::Asleep,
        Status::Stopped,
        Status::Failed,
    ];

    /// Its word in the list head.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Status::Awake => "Awake",
            Status::Asleep => "Asleep",
            Status::Stopped => "Stopped",
            Status::Failed => "Failed",
        }
    }

    /// The status `c` counts under.
    #[must_use]
    pub fn of(c: &Container) -> Status {
        use crate::ending::Ending;
        match (container::phase(c), c.exit_code) {
            (ContainerPhase::Running | ContainerPhase::Waking, _) => Status::Awake,
            (ContainerPhase::Asleep | ContainerPhase::Dozing, _) => Status::Asleep,
            (ContainerPhase::Exited, Some(code)) => match Ending::of_container(c, code) {
                Ending::Stopped | Ending::Interrupted => Status::Stopped,
                e if e.clean(code) => Status::Stopped,
                _ => Status::Failed,
            },
            (ContainerPhase::Exited | ContainerPhase::Created, _) => Status::Stopped,
        }
    }

    /// Whether it is one that [`groups`] leaves out unless asked for `all` (as Home's glance does not ask).
    #[must_use]
    pub const fn stopped(self) -> bool {
        matches!(self, Status::Stopped | Status::Failed)
    }
}

/// How many containers count under each status, in [`Status::ALL`]'s order, those with none left out.
#[must_use]
pub fn statuses(items: &[Container]) -> Vec<(Status, usize)> {
    Status::ALL
        .into_iter()
        .map(|s| (s, items.iter().filter(|c| Status::of(c) == s).count()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// `4 awake · 1 asleep · 1 stopped · 1 failed · 196 MB`: every container by the list head's filters (awake always
/// said), so each figure is what its filter shows, with what the awake ones hold.
#[must_use]
pub fn summary(items: &[Container]) -> Line {
    let mut parts = counts_said(&statuses(items));
    let held = held_now(items);
    if held > 0 {
        parts.push(self::held(held));
    }
    Line::new().span(Tone::Dim, parts.join(" · "))
}

/// What the awake ones of `items` hold.
#[must_use]
pub fn held_now(items: &[Container]) -> u64 {
    items
        .iter()
        .filter(|c| container::is_awake(c))
        .filter_map(|c| c.memory_bytes)
        .sum()
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
