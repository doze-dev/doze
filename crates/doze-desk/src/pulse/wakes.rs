//! What woke, from the journal each running stack keeps (`crate::events`, the last [`EVENTS_KEPT`] of a stack): the
//! wakes since local midnight, their median and one bar an hour; the last wake and why; and the last few events
//! across stacks, for Home's Recent. Only what the desk holds is counted: when a stack's kept events start after
//! midnight, [`Day::from`] says from when, and the words say "since" it rather than "today". A stopped stack's journal
//! is not followed, so its wakes are not here.

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use doze_display::{Cause, EventKind, Tone, first_line};

use super::name_of;
use crate::events::EVENTS_KEPT;
use crate::page::time::Zone;
use crate::view::StackView;

/// One wake: an instance's start that finished (the journal's `ready`), with what asked for it (its `wake`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wake {
    pub stack: String,
    pub key: String,
    pub instance: String,
    pub at: SystemTime,
    pub took: Duration,
    pub cause: Cause,
}

/// The wakes of the day, as far as the kept events reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    pub count: usize,
    pub median: Option<Duration>,
    /// One count an hour, from [`Day::from`]'s hour to now's.
    pub bars: Vec<u32>,
    /// Local midnight, or later when a stack's kept events start later (then `whole` is false).
    pub from: SystemTime,
    pub whole: bool,
    /// The newest wake kept, today or not.
    pub last: Option<Wake>,
}

/// One line of Recent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    /// `23:28` today, `Dec 12` before.
    pub at: String,
    /// `catalog woke`.
    pub what: String,
    /// `market · in 38 ms · a connection`.
    pub why: String,
    pub tone: Tone,
    pub key: String,
    pub instance: String,
}

fn tasks(st: &StackView) -> Vec<&str> {
    st.instances
        .iter()
        .filter(|v| v.kind == "task")
        .map(|v| v.name.as_str())
        .collect()
}

/// A stack's wakes, oldest first: each `ready` of a service (tasks' runs are not wakes), with its `wake`'s cause.
pub(super) fn of_stack(st: &StackView) -> Vec<Wake> {
    let skip = tasks(st);
    let name = name_of(st);
    let key = st.key.dir().to_string_lossy().into_owned();
    let mut asked: HashMap<String, Cause> = HashMap::new();
    let mut out = Vec::new();
    for e in st.events.said() {
        match e.kind {
            EventKind::Wake => {
                asked.insert(e.instance.clone(), e.cause.clone());
            }
            EventKind::Ready if !skip.contains(&e.instance.as_str()) => out.push(Wake {
                stack: name.clone(),
                key: key.clone(),
                cause: asked.remove(&e.instance).unwrap_or_default(),
                instance: e.instance.clone(),
                at: e.time,
                took: e.took,
            }),
            _ => {}
        }
    }
    out
}

/// Where a stack's kept events start, when it holds as many as it keeps (older ones were let go).
fn cut(st: &StackView) -> Option<SystemTime> {
    if st.events.len() < EVENTS_KEPT {
        return None;
    }
    st.events.first().and_then(|e| e.time.to_system_time())
}

/// When an event was, on a line of Recent: `23:28` today, `Dec 12` before.
pub(super) fn stamp(t: SystemTime, today: SystemTime, zone: Zone) -> String {
    if t >= today { zone.hm(t) } else { zone.date(t) }
}

/// The day's wakes across `stacks`, and the shared containers' (`once`), as of `now` in `zone`.
#[must_use]
pub fn day(stacks: &[StackView], once: Vec<Wake>, now: SystemTime, zone: Zone) -> Day {
    let midnight = zone.midnight(now);
    let from = stacks
        .iter()
        .filter_map(cut)
        .filter(|t| *t > midnight)
        .max()
        .unwrap_or(midnight)
        .min(now);
    let all: Vec<Wake> = stacks.iter().flat_map(of_stack).chain(once).collect();
    let (first, last_hour) = (zone.hour(from), zone.hour(now));
    let mut bars = vec![0u32; last_hour.saturating_sub(first) + 1];
    let mut took: Vec<Duration> = Vec::new();
    for w in all.iter().filter(|w| w.at >= from && w.at <= now) {
        if let Some(b) = bars.get_mut(zone.hour(w.at).saturating_sub(first)) {
            *b += 1;
        }
        took.push(w.took);
    }
    took.sort();
    Day {
        count: took.len(),
        median: took.get(took.len().saturating_sub(1) / 2).copied(),
        bars,
        from,
        whole: from == midnight,
        last: all.into_iter().max_by_key(|w| w.at),
    }
}

/// How long a wake took: `38 ms`, `1.2 s`.
#[must_use]
pub fn took(d: Duration) -> String {
    let ms = d.as_millis();
    match ms {
        0..1000 => format!("{ms} ms"),
        // Tenths while they say something: `2.1 s`, never `6.0 s`; whole seconds from ten on.
        1000..10_000 if ms % 1000 >= 100 => format!("{}.{} s", ms / 1000, ms % 1000 / 100),
        _ => format!("{} s", ms / 1000),
    }
}

/// Why it woke, after the time it took: `for a connection`; nothing when the journal does not say.
#[must_use]
pub fn because(c: &Cause) -> Option<String> {
    match c {
        Cause::Connection => Some("for a connection".to_owned()),
        Cause::Dependency(by) => Some(format!("for {by}")),
        Cause::Command => Some("because you asked".to_owned()),
        Cause::Watch(path) => Some(format!("after {path} changed")),
        Cause::Restart => Some("after a crash".to_owned()),
        Cause::Idle | Cause::Shutdown | Cause::Unknown => None,
    }
}

/// A cause in a few words, for a Recent line.
fn short(c: &Cause) -> Option<String> {
    match c {
        Cause::Connection => Some("a connection".to_owned()),
        Cause::Dependency(by) => Some(format!("{by} needed it")),
        Cause::Command => Some("you asked".to_owned()),
        Cause::Idle => Some("idle".to_owned()),
        Cause::Shutdown => Some("the stack stopped".to_owned()),
        Cause::Restart => Some("restart policy".to_owned()),
        Cause::Watch(path) => Some(format!("{path} changed")),
        Cause::Unknown => None,
    }
}

/// A module's condition raised or cleared (`bad: title`, `warn: title`, `cleared: title`), as a row of Recent.
fn health(detail: &str) -> (&'static str, Vec<String>, Tone) {
    match detail.split_once(": ") {
        Some(("cleared", title)) => ("is well again", vec![title.to_owned()], Tone::Good),
        Some(("bad", title)) => ("reported", vec![title.to_owned()], Tone::Bad),
        Some((_, title)) => ("reported", vec![title.to_owned()], Tone::Warn),
        None => ("reported", vec![detail.to_owned()], Tone::Warn),
    }
}

/// What a stop is called: only a restart stops something for a saved file.
fn stopped(why: &Cause) -> &'static str {
    match why {
        Cause::Watch(_) => "restarted",
        _ => "slept",
    }
}

/// The last `n` events across `stacks`, newest first: wakes (with what asked), sleeps, crashes, restarts, give-ups,
/// failed starts and a module's conditions; and the shared containers' own lines (`once`). A `wake` is said by its
/// `ready`; steps and pins are not news here.
#[must_use]
pub fn recent(
    stacks: &[StackView],
    once: Vec<(SystemTime, Recent)>,
    (now, zone): (SystemTime, Zone),
    n: usize,
) -> Vec<Recent> {
    let today = zone.midnight(now);
    let mut out = once;
    for st in stacks {
        let skip = tasks(st);
        let name = name_of(st);
        let key = st.key.dir().to_string_lossy().into_owned();
        let mut asked: HashMap<String, Cause> = HashMap::new();
        for e in st.events.said() {
            let inst = e.instance.clone();
            let task = skip.contains(&inst.as_str());
            let (what, rest, tone) = match &e.kind {
                EventKind::Wake => {
                    asked.insert(inst, e.cause.clone());
                    continue;
                }
                EventKind::Ready if task => {
                    ("ran", vec![first_line(&e.detail).to_owned()], Tone::Good)
                }
                EventKind::Ready => {
                    let c = asked.remove(&inst).unwrap_or_default();
                    let mut r = vec![format!("in {}", took(e.took))];
                    r.extend(short(&c));
                    ("woke", r, Tone::Bright)
                }
                EventKind::Sleep => (
                    stopped(&e.cause),
                    short(&e.cause).into_iter().collect(),
                    Tone::Text,
                ),
                EventKind::Crash => (
                    "crashed",
                    vec![first_line(&e.detail).to_owned()],
                    Tone::Warn,
                ),
                EventKind::Restart => (
                    "restarted",
                    short(&e.cause).into_iter().collect(),
                    Tone::Text,
                ),
                EventKind::GiveUp => (
                    "gave up restarting",
                    vec![first_line(&e.detail).to_owned()],
                    Tone::Bad,
                ),
                EventKind::Failed => (
                    "failed to start",
                    vec![first_line(&e.detail).to_owned()],
                    Tone::Bad,
                ),
                EventKind::Health => health(&e.detail),
                EventKind::Step | EventKind::Pin | EventKind::Other(_) => continue,
            };
            let why: Vec<String> = std::iter::once(name.clone())
                .chain(rest.into_iter().filter(|s| !s.is_empty()))
                .collect();
            out.push((
                e.time,
                Recent {
                    at: stamp(e.time, today, zone),
                    what: format!("{inst} {what}"),
                    why: why.join(" · "),
                    tone,
                    key: key.clone(),
                    instance: inst,
                },
            ));
        }
    }
    out.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    out.into_iter().take(n).map(|(_, r)| r).collect()
}
