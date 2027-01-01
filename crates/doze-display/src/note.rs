//! The sentence beside a row: why it is awake, what is wrong, when it sleeps.

use std::time::{Duration, SystemTime};

use crate::gotime;
use crate::model::{Holder, Instance, State};

/// A sentence, and whether it reports a problem and should be drawn as one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// The words.
    pub text: String,
    /// It is a problem.
    pub bad: bool,
}

/// `s` up to its first newline. (Go: `FirstLine`.)
#[must_use]
pub fn first_line(s: &str) -> &str {
    s.split_once('\n').map_or(s, |(line, _)| line)
}

/// What to do about a failure, where the daemon knows it: its second line, `fix: …`. One further down can be the program's
/// own.
#[must_use]
pub fn fix(last_error: &str) -> Option<&str> {
    last_error.lines().nth(1)?.strip_prefix("fix: ")
}

/// The note beside an instance's row. A running instance with a condition says its worst one (a problem only when `bad`). `idle` is the stack's idle time, which an instance's own overrides.
/// (Go: `Note`.)
#[must_use]
pub fn note(v: &Instance, idle: Duration, now: SystemTime) -> Said {
    if let Some(text) = crate::words::kept_asleep(v) {
        return Said { text, bad: false };
    }
    if let Some(text) = crate::pulling::pulling(v, now) {
        return Said { text, bad: false };
    }
    if let Some(text) = crate::first_start::said(v) {
        return Said { text, bad: false };
    }
    if v.shared.is_some() {
        let snap = crate::Snapshot {
            idle_timeout: idle,
            ..crate::Snapshot::default()
        };
        return Said {
            text: crate::shared::because(v, &snap, now),
            bad: crate::troubled(v),
        };
    }
    if matches!(v.state, State::Crashing | State::Failed) {
        return Said {
            text: first_line(&v.last_error).to_owned(),
            bad: true,
        };
    }
    if v.tainted {
        let mut text = "its last sync did not finish".to_owned();
        if !v.last_error.is_empty() {
            text.push_str(": ");
            text.push_str(first_line(&v.last_error));
        }
        return Said { text, bad: true };
    }
    if let Some((text, level)) = crate::health::said(v) {
        return Said {
            text,
            bad: level == crate::health::Unwell::Bad,
        };
    }
    if !v.last_error.is_empty() && !v.state.awake() {
        return Said {
            text: first_line(&v.last_error).to_owned(),
            bad: false,
        };
    }
    Said {
        text: held(v, idle, now),
        bad: false,
    }
}

/// What keeps a well one awake, or when it sleeps.
fn held(v: &Instance, idle: Duration, now: SystemTime) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !v.name_held.is_empty() {
        parts.push(v.name_held.clone());
    }
    let by: Vec<&str> = v.holders.iter().filter_map(dependant).collect();
    // the last connection holder's count, as the daemon sends one
    let clients = v.holders.iter().rev().find_map(|h| {
        if let Holder::Connections(n) = h {
            Some(*n)
        } else {
            None
        }
    });
    if !by.is_empty() {
        parts.push(format!("held by {}", by.join(", ")));
    }
    parts.extend(v.holders.iter().filter_map(session).map(str::to_owned));
    if v.keep_awake {
        parts.push("pinned".to_owned());
    }
    if v.name_only {
        parts.push("by name only: 127.0.0.1 has this port taken".to_owned());
    }
    let idle = gotime::nanos(if v.idle_after.is_zero() {
        idle
    } else {
        v.idle_after
    });
    let quiet = parts.is_empty() && clients.unwrap_or(0) == 0 && v.state == State::Idle && idle > 0;
    let quiet = quiet && !crate::is_left_awake(v);
    if quiet && v.idle_since.is_some() {
        let left = idle.wrapping_sub(gotime::since(now, v.idle_since));
        if left > 0 {
            let left = if crate::grain::is_coarse() {
                crate::format::countdown_nanos(left)
            } else {
                gotime::duration_string(gotime::round(left, gotime::SECOND))
            };
            parts.push(format!("sleeps in {left}"));
        }
    }
    parts.join(" · ")
}

/// What uses it inside its container, or what it does by itself.
pub(crate) fn session(h: &Holder) -> Option<&str> {
    match h {
        Holder::Session(by) | Holder::Work(by) => Some(by),
        _ => None,
    }
}

/// What it does by itself.
pub(crate) fn work(h: &Holder) -> Option<&str> {
    match h {
        Holder::Work(by) => Some(by),
        _ => None,
    }
}

pub(crate) fn dependant(h: &Holder) -> Option<&str> {
    match h {
        Holder::Dependant(name) => Some(name),
        _ => None,
    }
}
