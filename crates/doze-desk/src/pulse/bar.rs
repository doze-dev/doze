//! The status bar at the foot of every page (direction A, option 1): Stacks, Containers, Names and docker, each a
//! button that opens where that part is fixed, then Doze's own cost. A part's dot turns amber or red with the Needs
//! you item about it, so the bar and Needs you never disagree.

use std::time::SystemTime;

use doze_display::{Tone, awake_now, sets_up};

use crate::attention::{Attention, Item, MachinePart, to_fix};
use crate::containers::DOCKER_ITEM;
use crate::containers::status::StatusLine;
use crate::library::{Check, NOT_ALL_STOPPED};
use crate::view::StackView;

/// Where a part opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goes {
    Home,
    Containers,
    /// Settings › Machine.
    Machine,
    /// Containers › Engine, whose Docker card points docker here.
    Engine,
}

/// One part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seg {
    pub label: &'static str,
    pub value: String,
    pub tone: Tone,
    pub goes: Goes,
}

/// The bar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bar {
    pub segs: Vec<Seg>,
    /// `Doze 142 MB · 0.3% CPU`.
    pub own: String,
}

/// The worst open item `of` picks: red, amber, or nothing.
fn worst(a: &Attention, of: impl Fn(&Item) -> bool) -> Option<Tone> {
    let open = a.items.iter().filter(|i| !i.fixed && of(i));
    let mut tone = None;
    for i in open {
        if i.red {
            return Some(Tone::Bad);
        }
        tone = Some(Tone::Warn);
    }
    tone
}

fn is_stack(i: &Item) -> bool {
    !i.key.is_empty() && i.key != crate::containers::KEY
}

fn is_machine(i: &Item) -> bool {
    i.key.is_empty()
}

fn stacks_seg(stacks: &[StackView], shared_awake: usize, a: &Attention, now: SystemTime) -> Seg {
    let up: Vec<&StackView> = stacks.iter().filter(|s| s.running).collect();
    // What one that does not answer had awake is not known to be now.
    let silent = up.iter().filter(|s| s.daemon_lost(now)).count();
    let own: usize = up
        .iter()
        .filter(|s| !s.daemon_lost(now))
        .map(|s| {
            s.words()
                .instances
                .iter()
                .filter(|i| i.counts() && awake_now(i) && !sets_up(i))
                .count()
        })
        .sum();
    let awake = own + shared_awake;
    let value = match (stacks.len(), up.len()) {
        (0, _) => "none yet".to_owned(),
        (_, 0) => "none up".to_owned(),
        (_, 1) if silent == 1 => "1 up · does not answer".to_owned(),
        (_, u) if silent == 1 => format!("{u} up · 1 does not answer · {awake} awake"),
        (_, u) if silent > 1 => format!("{u} up · {silent} do not answer · {awake} awake"),
        (_, u) => format!("{u} up · {awake} awake"),
    };
    let left: Vec<&StackView> = stacks.iter().filter(|s| s.still_runs.is_some()).collect();
    let red = a.items.iter().filter(|i| i.red && !i.fixed && is_stack(i));
    let value = match (left.as_slice(), silent, red.count()) {
        ([one], ..) => format!("{value} · {} {NOT_ALL_STOPPED}", super::name_of(one)),
        ([_, ..], ..) => format!("{value} · {} {NOT_ALL_STOPPED}", left.len()),
        (_, 0, n) if n > 0 => format!("{value} · {n} need{} you", if n == 1 { "s" } else { "" }),
        _ => value,
    };
    // Also of what was put aside.
    let calm = match (silent + left.len(), up.is_empty()) {
        (1.., _) => Tone::Bad,
        (0, true) => Tone::Dim,
        (0, false) => Tone::Good,
    };
    Seg {
        label: "Stacks",
        value,
        tone: worst(a, is_stack).unwrap_or(calm),
        goes: Goes::Home,
    }
}

fn containers_seg(line: &StatusLine, a: &Attention) -> Seg {
    let engine = line.engine.as_ref();
    let value = match (line.running.is_empty(), engine) {
        (_, None) => "looking…".to_owned(),
        (true, Some((_, e))) => e.clone(),
        (false, Some((_, e))) => format!("{} · {e}", line.running),
    };
    let calm = match engine.map(|e| e.0) {
        Some("g") => Tone::Good,
        Some("r") => Tone::Bad,
        Some("y") => Tone::Warn,
        Some("b") => Tone::Cool,
        _ => Tone::Dim,
    };
    Seg {
        label: "Containers",
        value,
        tone: worst(a, |i| {
            i.key == crate::containers::KEY && i.id != DOCKER_ITEM
        })
        .unwrap_or(calm),
        goes: Goes::Containers,
    }
}

/// The Names part: what of Needs you's machine fold (`to_fix`) is about names and https, by name ("network and https
/// to fix"), so it says what it counts; the rest of that fold (doze on PATH) is the app's, not names'.
fn names_seg(checks: &[Check], parts: &[MachinePart], a: &Attention) -> Seg {
    let ours: Vec<&Check> = checks.iter().filter(|c| c.section == "names").collect();
    let wrong: Vec<&str> = to_fix(parts)
        .into_iter()
        .filter(|p| p.section != "app")
        .map(|p| p.name.as_str())
        .collect();
    let (value, calm) = if ours.is_empty() && parts.is_empty() {
        ("checking…".to_owned(), Tone::Dim)
    } else if ours.iter().any(|c| c.off) {
        ("switched off".to_owned(), Tone::Dim)
    } else if wrong.is_empty() {
        ("in place".to_owned(), Tone::Good)
    } else {
        (
            format!("{} to fix", crate::overview::and_list(&wrong)),
            Tone::Warn,
        )
    };
    Seg {
        label: "Names",
        value,
        tone: worst(a, is_machine).unwrap_or(calm),
        goes: Goes::Machine,
    }
}

/// The bar, from the stacks (and how many shared containers are awake, each once), the status line's words, the machine's checks and parts (Needs you's), and Needs you.
#[must_use]
pub fn bar(
    (stacks, shared_awake): (&[StackView], usize),
    line: &StatusLine,
    (checks, parts): (&[Check], &[MachinePart]),
    a: &Attention,
    now: SystemTime,
) -> Bar {
    let mut segs = vec![
        stacks_seg(stacks, shared_awake, a, now),
        containers_seg(line, a),
        names_seg(checks, parts, a),
    ];
    if let Some(d) = &line.docker {
        segs.push(Seg {
            label: "docker",
            value: d.text.strip_prefix("docker ").unwrap_or(&d.text).to_owned(),
            tone: worst(a, |i| i.id == DOCKER_ITEM).unwrap_or(if d.calm {
                Tone::Good
            } else {
                Tone::Warn
            }),
            goes: Goes::Engine,
        });
    }
    Bar {
        segs,
        own: line.own.clone(),
    }
}
