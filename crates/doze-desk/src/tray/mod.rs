//! The menu bar, as data: a short menu for a glance and the few things pressed most, which brings the person back
//! into the app for the rest. The bat alone (never a number), the alert mark when something needs you, then:
//!
//! - what needs you, at most [`RED_SHOWN`];
//! - the favourites, at most [`crate::favourites::MOST`]: a stack with its submenu, or a page to open;
//! - what else is running, at most [`RUNNING_SHOWN`], and "All stacks…", which says how many are not listed;
//! - one line for the containers outside every stack;
//! - Open doze, Search or do…, Settings…, Quit.
//!
//! No submenu holds a submenu. [`build`] reads the stacks, [`menu`] makes the entries, and the app turns those into
//! native items only when their [`signature`] changes. Reading the menu wakes nothing. The words come from
//! `doze-display`, so the menu bar, the CLI and the window say the same thing.

mod menu;
mod needs;
#[cfg(test)]
mod tests;

use std::time::SystemTime;

use doze_control::types::journal::kind;
use doze_display as words;

use crate::conn::Conn;
use crate::view::StackView;

pub use menu::{Bar, Cmd, Entry, StackCmd, menu, signature, text};
pub use needs::{NeedLine, Needs, RED_SHOWN, needs_of};

/// How many running stacks the menu lists besides the favourites.
pub const RUNNING_SHOWN: usize = 5;

/// What a stopped stack's line says, as its page does.
const STOPPED: &str = crate::overview::Look::STOPPED.word;

/// The menu bar, as data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Model {
    /// The alert mark: something crashed, or a task failed. The app sets it from Needs you's red count, as the bell
    /// counts it.
    pub needs_you: bool,
    /// One line for a hover: "doze · 4 awake".
    pub tooltip: String,
    /// One per stack, by name.
    pub lines: Vec<Line>,
}

/// One stack in the menu: its name, and a second half saying how it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub key: crate::StackKey,
    pub name: String,
    pub running: bool,
    /// "4 awake · 551 MB", "search is crashing · try 2 of 5"; "stopped".
    pub sub: String,
    /// This stack is what the alert mark is about.
    pub trouble: bool,
    /// Something in it is awake.
    pub awake: bool,
    /// When something in it last woke, or it came up.
    pub used: Option<SystemTime>,
}

/// The menu bar's model from what the hub knows at `now`.
#[must_use]
pub fn build(stacks: &[StackView], now: SystemTime) -> Model {
    let mut m = Model {
        tooltip: "doze".into(),
        ..Model::default()
    };
    let mut awake = 0;
    for st in stacks {
        let name = if st.name.is_empty() {
            "a stack".to_owned()
        } else {
            st.name.clone()
        };
        let mut l = Line {
            key: st.key.clone(),
            name,
            running: st.running,
            sub: if st.still_runs.is_some() {
                crate::library::NOT_ALL_STOPPED.to_owned()
            } else {
                STOPPED.to_owned()
            },
            trouble: st.still_runs.is_some(),
            awake: false,
            used: None,
        };
        if st.running {
            awake += how(&mut l, st, now);
        }
        m.needs_you |= l.trouble;
        m.lines.push(l);
    }
    m.lines.sort_by(|a, b| a.name.cmp(&b.name));
    let up = stacks.iter().filter(|s| s.running).count();
    let silent = stacks.iter().filter(|s| s.daemon_lost(now)).count();
    // What one that does not answer had awake is not known to be now.
    let known = format!("{awake} {}", words::Look::Awake.word());
    m.tooltip = match (up, silent) {
        (0, _) => m.tooltip,
        (_, 0) => format!("doze · {known}"),
        (u, s) if u == s => format!("doze · {}", unanswered(s)),
        (_, s) => format!("doze · {known} · {s} {}", unanswered(s)),
    };
    m
}

/// Of `n` stacks.
fn unanswered(n: usize) -> &'static str {
    match n {
        1 => "does not answer",
        _ => "do not answer",
    }
}

/// Fills in how a running stack is; returns how many of its services are awake.
fn how(l: &mut Line, st: &StackView, now: SystemTime) -> usize {
    if st.daemon_lost(now) {
        (l.trouble, l.used) = (true, st.since);
        "doze does not answer".clone_into(&mut l.sub);
        return 0;
    }
    let snap = st.words_at(now);
    let t = words::tally(&snap.instances);
    l.awake = t.awake + t.waking + t.dozing > 0;
    let woke = st.events.iter().rev().find(|e| e.kind == kind::WAKE);
    l.used = woke.and_then(|e| e.time.to_system_time()).max(st.since);
    l.sub = if let Some(v) = snap.instances.iter().find(|v| words::troubled(v)) {
        // The first thing wrong is the line: what, and the try.
        l.trouble = true;
        let mut b = words::because(v, &snap, now);
        // Not the countdown ("next in 3s"): it would rebuild the menu every second. Needs you's detail says it.
        if let Some(i) = b.find(" · next in ") {
            b.truncate(i);
        }
        let look = words::look(v).word();
        if b.is_empty() {
            format!("{} is {look}", v.name)
        } else {
            format!("{} is {look} · {b}", v.name)
        }
    } else if st.all_asleep() {
        crate::ALL_ASLEEP.to_owned()
    } else {
        running_sub(st.conn_shown(now), &t)
    };
    t.awake
}

/// A running stack's quiet half: its connection when it is not live, else what is awake, dozing and waking, and
/// the memory of what serves.
fn running_sub(conn: Conn, t: &words::Tally) -> String {
    match conn {
        Conn::Connecting => "connecting…".into(),
        Conn::Down => "doze does not answer".into(),
        Conn::Live => {
            let mut s = format!("{} {}", t.awake, words::Look::Awake.word());
            if t.dozing > 0 {
                s = format!("{s} · {} {}", t.dozing, words::Look::Dozing.word());
            }
            if t.waking > 0 {
                s = format!("{s} · {} {}", t.waking, words::Look::Waking.word());
            }
            if t.ram > 0 {
                s = format!(
                    "{s} · {}",
                    words::mb(i64::try_from(t.ram).unwrap_or(i64::MAX))
                );
            }
            s
        }
    }
}

/// Which of the running `lines` the menu lists, at most [`RUNNING_SHOWN`]: those in trouble first, then those with
/// something awake, then the ones woken most recently. They keep the order they came in (by name), so a stack waking
/// does not move the others about.
#[must_use]
pub fn shown<'a>(lines: &[&'a Line]) -> Vec<&'a Line> {
    let mut ranked: Vec<(usize, &Line)> = lines.iter().copied().enumerate().collect();
    ranked.sort_by_key(|(_, l)| std::cmp::Reverse((l.trouble, l.awake, l.used)));
    ranked.truncate(RUNNING_SHOWN);
    ranked.sort_by_key(|(place, _)| *place);
    ranked.into_iter().map(|(_, l)| l).collect()
}
