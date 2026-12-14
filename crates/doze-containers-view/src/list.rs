//! The Containers tab's list (storyboard app-06): each container's row with the reason beside its state word, the
//! groups with what each is, the summary over the list, and whether a container's switch is on.

use crate::container::{self, GroupKind, Row};
use crate::format::{clock, count, held, span, tilde, took};
use crate::home::COMPOSE_DIR;
use crate::invocation::Invocation;
use crate::text::Line;
use crate::{wake, who};
use doze_containers_proto::control::{ContainerPhase, ContainerView, EngineView, Sleep, VmPhase};
use doze_display::Tone;

/// Why a container is in its state, or what changes it: `sleeps in 4:12`, `2 connections`, `wakes on a
/// connection`, `listens on loopback only`, `frozen · wakes at once`, `a connection is waiting`, `woken by a connection · 702 ms` (for
/// [`wake::JUST_WOKE_MS`] after it), `cannot wake: the engine is down`, `by docker stop`, `exit code 1`. Nothing
/// when there is nothing true to say. A countdown is said only from the engine's own `idle_since_ms`; without it
/// the rule is said (`sleeps after 5m idle`), and a connection count only when the engine counts them.
#[must_use]
pub fn reason(c: &ContainerView, engine: Option<&EngineView>, now_ms: u64) -> Option<String> {
    match c.phase {
        ContainerPhase::Asleep => Some(
            if engine.is_some_and(|e| e.vm == VmPhase::Failed) {
                "cannot wake: the engine is down"
            } else if crate::address::of(c, true).is_none() {
                "wakes on use"
            } else {
                "wakes on a connection"
            }
            .to_owned(),
        ),
        ContainerPhase::Dozing => Some("frozen · wakes at once".to_owned()),
        ContainerPhase::Running => just_woke(c, now_ms).or_else(|| awake_reason(c, now_ms)),
        ContainerPhase::Exited => who::stopped_by(c, &Invocation::DOZE).or_else(|| {
            c.exit_code
                .filter(|code| *code != 0)
                .map(|code| format!("exit code {code}"))
        }),
        ContainerPhase::Created => Some("never started".to_owned()),
        ContainerPhase::Waking => who::waking_for(c),
    }
}

/// `woken by a connection · 702 ms`: the whole wait of its last wake, for a few seconds after it.
fn just_woke(c: &ContainerView, now_ms: u64) -> Option<String> {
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

fn awake_reason(c: &ContainerView, now_ms: u64) -> Option<String> {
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
            "sleeps in {}",
            clock((since + rule_ms).saturating_sub(now_ms))
        ),
        None => format!("sleeps after {} idle", span(rule_ms)),
    })
}

/// Whether its switch is on: a sleeping container's stays on, because asleep is not off.
#[must_use]
pub fn switch_on(c: &ContainerView) -> bool {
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

fn list_row(c: &ContainerView, engine: Option<&EngineView>, now_ms: u64, fronted: bool) -> ListRow {
    ListRow {
        row: Row::of(c, now_ms, fronted),
        reason: reason(c, engine, now_ms),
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
    items: &[ContainerView],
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
            members.sort_by(|a, b| a.name.cmp(&b.name));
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
                    .map(|c| list_row(c, engine, now_ms, at.fronted))
                    .collect(),
            }
        })
        .collect();
    // `GroupKind` orders the lone ones first (the terminal's order); the tab ends with them.
    out.sort_by_key(|g| g.kind == GroupKind::OnTheirOwn);
    out
}

/// How many of them count as awake in every count (Home's, the list's, `top`'s): running, not waking or dozing.
pub fn awake<'a>(items: impl IntoIterator<Item = &'a ContainerView>) -> usize {
    items
        .into_iter()
        .filter(|c| c.phase == ContainerPhase::Running)
        .count()
}

/// `4 awake`, `1 asleep`, `1 stopped`: how many containers are in each state, the states with none left out
/// (awake is always said). The list's summary and the live view's line of counts are both made of these.
#[must_use]
pub fn counts(items: &[ContainerView]) -> Vec<String> {
    let n = |f: &dyn Fn(ContainerPhase) -> bool| items.iter().filter(|c| f(c.phase)).count();
    let stopped = n(&|p| matches!(p, ContainerPhase::Exited | ContainerPhase::Created));
    let mut parts = vec![format!("{} awake", awake(items))];
    for phase in [
        ContainerPhase::Waking,
        ContainerPhase::Dozing,
        ContainerPhase::Asleep,
    ] {
        let k = n(&|p| p == phase);
        if k > 0 {
            parts.push(format!("{k} {}", container::state_word(phase)));
        }
    }
    if stopped > 0 {
        parts.push(format!("{stopped} stopped"));
    }
    parts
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
    pub fn of(c: &ContainerView) -> Status {
        use crate::ending::Ending;
        match (c.phase, c.exit_code) {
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
pub fn statuses(items: &[ContainerView]) -> Vec<(Status, usize)> {
    Status::ALL
        .into_iter()
        .map(|s| (s, items.iter().filter(|c| Status::of(c) == s).count()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// `4 awake · 1 asleep · 1 stopped · 1 failed · 196 MB`: every container by the list head's filters (awake always
/// said), so each figure is what its filter shows (owner, 2026-12-14), with what the awake ones hold.
#[must_use]
pub fn summary(items: &[ContainerView]) -> Line {
    let by = statuses(items);
    let mut parts: Vec<String> = Status::ALL
        .into_iter()
        .filter_map(|s| {
            let n = by.iter().find(|(x, _)| *x == s).map_or(0, |(_, n)| *n);
            (n > 0 || s == Status::Awake).then(|| format!("{n} {}", s.word().to_lowercase()))
        })
        .collect();
    let held: u64 = items
        .iter()
        .filter(|c| container::is_awake(c))
        .filter_map(|c| c.memory_bytes)
        .sum();
    if held > 0 {
        parts.push(self::held(held));
    }
    Line::new().span(Tone::Dim, parts.join(" · "))
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
