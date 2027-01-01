//! Home's stack cards: a stack's name and what it is made of, one cell per service in its state, the state in words,
//! what it holds and how many are connected, and the last thing that happened to it with how long it has been up.
//! The whole card opens the stack; acting on it is the stack page's and ⌘K's.

use std::time::SystemTime;

use doze_display::{self as words, EventKind, Look};

use super::kept;
use crate::library::{Bit, FOLDER_SILENT, LibStack};
use crate::view::StackView;

/// One service's cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Awake,
    Dozing,
    Waking,
    Failed,
    Asleep,
    Off,
    /// The stack is not up, or nobody can say now how it is.
    Stopped,
}

/// One card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Card {
    pub key: String,
    pub name: String,
    /// `4 modules · 9 apps · 1 service`.
    pub made: String,
    pub cells: Vec<Cell>,
    /// `11 awake · 3 asleep`, `search is crashing · try 2 of 5`, `stopped`, in toned runs.
    pub state: Vec<Bit>,
    /// `438 MB`; `0 MB` when all of it sleeps; empty when stopped or not measured yet.
    pub mem: String,
    /// `12 connections`, `72 MB when awake`, or empty.
    pub sub: String,
    /// `catalog woke 2m ago`, `slept 1h ago`, `last time: everything`.
    pub last: String,
    /// `up 8h`, `up 3d ago`, `never up`.
    pub up: String,
    /// Something in it needs the person.
    pub trouble: bool,
    /// Its figures are the last word of a daemon that does not answer now.
    pub last_word: bool,
}

fn cell(l: Look) -> Cell {
    match l {
        Look::Awake | Look::Running | Look::Done => Cell::Awake,
        Look::Dozing => Cell::Dozing,
        Look::Waking | Look::Restarting | Look::Waiting => Cell::Waking,
        Look::Failed | Look::Crashing | Look::Tainted | Look::Refused => Cell::Failed,
        Look::Asleep | Look::NotRun | Look::Unknown => Cell::Asleep,
        Look::Off | Look::Paused | Look::Stopped | Look::Stopping => Cell::Off,
        Look::Was(_) => Cell::Stopped,
    }
}

fn order(c: Cell) -> u8 {
    match c {
        Cell::Awake => 0,
        Cell::Dozing => 1,
        Cell::Waking => 2,
        Cell::Failed => 3,
        Cell::Asleep => 4,
        Cell::Off => 5,
        Cell::Stopped => 6,
    }
}

/// The newest thing that happened to the stack, and how long ago: `catalog woke 2m ago`.
fn last_event(st: &StackView, now: SystemTime) -> Option<String> {
    let tasks: Vec<&str> = st
        .instances
        .iter()
        .filter(|v| v.kind == "task")
        .map(|v| v.name.as_str())
        .collect();
    let e = st.events.said().iter().rev().find(|e| {
        matches!(
            e.kind,
            EventKind::Ready
                | EventKind::Sleep
                | EventKind::Crash
                | EventKind::Restart
                | EventKind::GiveUp
                | EventKind::Failed
        )
    })?;
    let verb = match e.kind {
        EventKind::Ready if tasks.contains(&e.instance.as_str()) => "ran",
        EventKind::Ready => "woke",
        EventKind::Sleep => "slept",
        EventKind::Crash => "crashed",
        EventKind::Restart => "restarted",
        EventKind::GiveUp => "gave up",
        // Short on the card, where it has one line: Needs you and Recent say "failed to start".
        _ => "failed",
    };
    let ago = words::ago(now.duration_since(e.time).unwrap_or_default());
    Some(format!("{} {verb} {ago} ago", e.instance))
}

fn conns(n: u64) -> String {
    match n {
        0 => "no connections".to_owned(),
        1 => "1 connection".to_owned(),
        n => format!("{n} connections"),
    }
}

/// A running stack's figures: its memory (when measured) and connections, or what its asleep services hold awake.
fn figures(card: &mut Card, st: &StackView) {
    let snap = st.words();
    let t = words::tally(&snap.instances);
    let awake: Vec<_> = st
        .instances
        .iter()
        .zip(&snap.instances)
        .filter(|(_, i)| i.counts() && words::awake_now(i))
        .collect();
    if awake.is_empty() {
        card.mem = "0 MB".to_owned();
        card.sub = kept::when_awake(st)
            .map(|b| {
                format!(
                    "{} when awake",
                    words::mb(i64::try_from(b).unwrap_or(i64::MAX))
                )
            })
            .unwrap_or_default();
        return;
    }
    if awake.iter().all(|(w, _)| w.ram > 0) {
        card.mem = words::mb(i64::try_from(t.ram).unwrap_or(i64::MAX));
    }
    card.sub = conns(t.conns);
}

/// The card of a stack, from its Library row (`row`, the same words the rest of the app says of it).
#[must_use]
pub fn card(row: &LibStack, st: &StackView, now: SystemTime) -> Card {
    let mut c = Card {
        key: row.key.clone(),
        name: row.name.clone(),
        made: row.made.clone(),
        up: row.when.clone(),
        trouble: !row.need.is_empty() || !row.broken.is_empty() || !row.missing.is_empty(),
        ..Card::default()
    };
    if c.made.is_empty() {
        // Its doze.hcl could not be read: where it is, in place of what it is made of.
        c.made = words::tilde(&st.dir, words::home().as_deref()).into_owned();
    }
    c.state = if !row.missing.is_empty() {
        vec![bad(&row.missing)]
    } else if !row.broken.is_empty() {
        vec![bad(&row.broken)]
    } else if row.need == FOLDER_SILENT {
        vec![Bit {
            text: row.need.clone(),
            tone: "warn",
        }]
    } else if !row.need.is_empty() {
        vec![bad(&row.need)]
    } else if st.running {
        state_words(st)
    } else {
        row.fig.clone()
    };
    if st.running {
        let snap = st.words_at(now);
        c.last_word = st.daemon_lost(now);
        c.cells = snap
            .instances
            .iter()
            .filter(|i| i.counts())
            .map(|i| cell(words::look(i)))
            .collect();
        c.cells.sort_by_key(|c| order(*c));
        figures(&mut c, st);
        c.last = last_event(st, now).unwrap_or_default();
    } else {
        c.cells = vec![Cell::Stopped; row.declared];
        c.last.clone_from(&row.sub);
        // The Library's `up 3d ago` reads as up now on a card that is stopped.
        if let Some(ago) = row.when.strip_prefix("up ") {
            c.up = format!("last up {ago}");
        }
    }
    c
}

/// What a dozing service is, said beside the awake count: up with nobody holding it, asleep at its timeout. Its
/// cells in the bar are amber, and this word is amber too.
pub const IDLE: &str = "idle";

/// A running stack's state words, counted as the head and the bar count them: dozing services are awake, so they are
/// said as idle ones among the awake: `14 awake, 1 idle`, or `8 awake, all idle`.
pub(super) fn state_words(st: &StackView) -> Vec<Bit> {
    let snap = st.words();
    let looks: Vec<Look> = snap
        .instances
        .iter()
        .filter(|i| i.counts())
        .map(words::look)
        .collect();
    let n = |l: Look| looks.iter().filter(|x| **x == l).count();
    let (dozing, awake) = (n(Look::Dozing), n(Look::Awake) + n(Look::Dozing));
    let dozing_said = match dozing {
        0 => None,
        d if d == awake => Some(format!("all {IDLE}")),
        d => Some(format!("{d} {IDLE}")),
    };
    // Counts in the words every surface takes from `Look`.
    let said = |k: usize, l: Look| (k > 0).then(|| format!("{k} {}", l.word()));
    let parts = [
        (said(awake, Look::Awake), "ok"),
        (dozing_said, "warn"),
        (said(n(Look::Waking), Look::Waking), "cool"),
        (said(n(Look::Asleep) + n(Look::NotRun), Look::Asleep), ""),
        (said(n(Look::Off) + n(Look::Paused), Look::Off), "dim"),
    ];
    let mut out: Vec<Bit> = Vec::new();
    for (text, tone) in parts {
        let Some(text) = text else { continue };
        if !out.is_empty() {
            // The idle ones are a part of the awake ones: a comma, not a new count.
            let joins = if tone == "warn" { ", " } else { " · " };
            out.push(Bit {
                text: joins.into(),
                tone: "",
            });
        }
        out.push(Bit { text, tone });
    }
    if out.is_empty() {
        out.push(Bit {
            text: "nothing awake".into(),
            tone: "dim",
        });
    }
    out
}

fn bad(text: &str) -> Bit {
    Bit {
        text: text.to_owned(),
        tone: "bad",
    }
}
