//! The Containers tab's list (storyboard app-06): each container's row with the reason beside its state word, the
//! groups with what each is, the summary over the list, and whether a container's switch is on.

use crate::container::{self, GroupKind, Row};
use crate::format::{clock, count, held, span, tilde, took};
use crate::home::{self, COMPOSE_DIR};
use crate::invocation::Invocation;
use crate::text::Line;
use crate::{wake, who};
use doze_containers_proto::control::{ContainerPhase, ContainerView, EngineView, Sleep, VmPhase};
use doze_display::Tone;

/// Why a container is in its state, or what changes it: `sleeps in 4:12`, `2 connections`, `wakes on a
/// connection`, `frozen · wakes at once`, `a connection is waiting`, `woken by a connection · 702 ms` (for
/// [`wake::JUST_WOKE_MS`] after it), `cannot wake: the engine is down`, `by docker stop`, `exit code 1`. Nothing
/// when there is nothing true to say. A countdown is said only from the engine's own `idle_since_ms`; without it
/// the rule is said (`sleeps after 5m idle`), and a connection count only when the engine counts them.
#[must_use]
pub fn reason(c: &ContainerView, engine: Option<&EngineView>, now_ms: u64) -> Option<String> {
    match c.phase {
        ContainerPhase::Asleep => Some(
            if engine.is_some_and(|e| e.vm == VmPhase::Failed) {
                "cannot wake: the engine is down"
            } else if home::local(c).is_empty() {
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
    /// The list's row, as every surface has it. Its address is the one a person on this machine uses
    /// (`localhost:5432`), or its name in a stack.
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

fn address(c: &ContainerView) -> String {
    if c.hostname.is_some() {
        return container::address(c);
    }
    match home::local(c).as_slice() {
        [] => "-".to_owned(),
        [first] => first.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    }
}

fn list_row(c: &ContainerView, engine: Option<&EngineView>, now_ms: u64) -> ListRow {
    let mut row = Row::of(c, now_ms);
    row.address = address(c);
    ListRow {
        row,
        reason: reason(c, engine, now_ms),
        on: switch_on(c),
    }
}

/// The list's groups: Compose projects by name, then stacks by name, then the containers on their own. Stopped
/// containers are left out unless `all`. `home` is the person's home folder.
#[must_use]
pub fn groups(
    items: &[ContainerView],
    engine: Option<&EngineView>,
    all: bool,
    now_ms: u64,
    home: Option<&str>,
) -> Vec<Group> {
    let (shown, _) = container::listed(items.to_vec(), all);
    let mut out: Vec<Group> = container::groups(&shown)
        .into_iter()
        .map(|(kind, mut members)| {
            members.sort_by(|a, b| a.name.cmp(&b.name));
            let (title, sub) = match &kind {
                GroupKind::OnTheirOwn => ("On their own".to_owned(), String::new()),
                GroupKind::Stack(name) => {
                    (name.clone(), "a stack · also on its own tab".to_owned())
                }
                GroupKind::Compose(name) => (
                    name.clone(),
                    members
                        .iter()
                        .find_map(|c| c.request.labels.get(COMPOSE_DIR))
                        .map_or_else(
                            || "compose".to_owned(),
                            |d| format!("compose · {}", tilde(d, home)),
                        ),
                ),
            };
            Group {
                kind,
                title,
                sub,
                rows: members
                    .iter()
                    .map(|c| list_row(c, engine, now_ms))
                    .collect(),
            }
        })
        .collect();
    // `GroupKind` orders the lone ones first (the terminal's order); the tab ends with them.
    out.sort_by_key(|g| g.kind == GroupKind::OnTheirOwn);
    out
}

/// `4 awake`, `1 asleep`, `1 stopped`: how many containers are in each state, the states with none left out
/// (awake is always said). The list's summary and the live view's line of counts are both made of these.
#[must_use]
pub fn counts(items: &[ContainerView]) -> Vec<String> {
    let n = |f: &dyn Fn(ContainerPhase) -> bool| items.iter().filter(|c| f(c.phase)).count();
    let stopped = n(&|p| matches!(p, ContainerPhase::Exited | ContainerPhase::Created));
    let mut parts = vec![format!("{} awake", n(&|p| p == ContainerPhase::Running))];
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

/// `4 awake · 1 asleep · 1 stopped · 196 MB`: every container, with what the awake ones hold.
#[must_use]
pub fn summary(items: &[ContainerView]) -> Line {
    let mut parts = counts(items);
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
