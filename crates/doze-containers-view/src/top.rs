//! The live view (`top`): what its header, its line of counts, its table and its legend say. The terminal UI draws
//! these and adds no word of its own, so the live view, the list and the app cannot disagree about a container.
//!
//! The table is the list's row ([`crate::container::Row`]) with what only a live view has: CPU and memory from the
//! `stats` stream, how often a container was woken and by what. A narrow window drops columns in one fixed order
//! ([`shape`]) and never wraps.

use crate::Container;
use crate::Here;
use crate::format::{bytes, seconds, span};
use crate::invocation::{Invocation, Os};
use crate::text::{Line, middle};
use crate::{disk, engine, list, wake};
use doze_containers_proto::control::{
    ContainerPhase, ContainerStatsView, DiskView, EngineView, VmPhase, WakeView,
};
use doze_display::Tone;

/// How long a finished wake stays in the header, in milliseconds.
#[path = "top_actions.rs"]
pub mod actions;
#[path = "top_details.rs"]
pub mod details;
#[path = "top_disk.rs"]
pub mod disk_view;
#[path = "top_files.rs"]
pub mod files;
#[path = "top_keys.rs"]
pub mod keys;
#[path = "top_row.rs"]
mod row;
#[path = "top_saving.rs"]
mod saving;
#[path = "top_search.rs"]
pub mod search;
#[path = "top_shelf.rs"]
pub mod shelf_view;
#[path = "top_stack.rs"]
pub mod stack;
#[path = "top_table.rs"]
mod table;
#[path = "top_vitals.rs"]
pub mod vitals;

pub use row::{Column, TopRow};
pub use saving::{Saving, saving};
pub use table::{Group, Shape, Sort, Table, groups, shape};

pub const WOKE_SHOWN_MS: u64 = 5000;
/// The ring that turns in the header while something is on its way: one frame each [`RING_MS`].
pub const RING: [&str; 4] = ["◜", "◝", "◞", "◟"];
/// How long one frame of [`RING`] stays, in milliseconds.
pub const RING_MS: u64 = 100;
/// The columns before the first title: the selection's margin, the mark and a space.
pub const MARGIN: usize = 5;

/// The ring's frame `elapsed_ms` after it began to turn.
#[must_use]
pub fn ring(elapsed_ms: u64) -> &'static str {
    let n = usize::try_from(elapsed_ms / RING_MS).unwrap_or(0) % RING.len();
    RING.get(n).copied().unwrap_or("◌")
}

/// A countdown as a clock: `30:00`, `4:12`, `1:02:03`.
#[must_use]
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    match (s / 3600, s % 3600 / 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// The header's left side: the program and the engine in one line. `woke` is a wake seen less than
/// [`WOKE_SHOWN_MS`] ago, with the container it was of; `turning_ms` is how long the ring has turned.
#[must_use]
pub fn header(
    v: &EngineView,
    woke: Option<(&WakeView, Option<&Container>)>,
    containers: &[Container],
    inv: &Invocation,
    (now_ms, turning_ms): (u64, u64),
) -> Line {
    let l = Line::of(format!(" {}   ", inv.program()));
    let since = v
        .since_ms
        .map(|at| format!(" {}", span(now_ms.saturating_sub(at))));
    match v.vm {
        VmPhase::Waking | VmPhase::Stopping => {
            let step = v.step.as_ref().map(|s| format!(" · {s}"));
            l.cool(format!(
                "{} {}{}",
                ring(turning_ms),
                engine::state_word(v.vm),
                step.unwrap_or_default()
            ))
        }
        VmPhase::Failed => l.then(engine::line(v, now_ms)),
        VmPhase::Asleep => {
            let held = v.daemon_bytes.map(|b| format!(" · {}", bytes(b)));
            l.dim(format!(
                "{}{}{}",
                engine::state(v.vm).plain(),
                since.unwrap_or_default(),
                held.unwrap_or_default()
            ))
        }
        VmPhase::Awake => {
            let mut l = l.then(engine::state(v.vm));
            if let Some(s) = since {
                l = l.span(
                    if woke.is_some() {
                        Tone::Good
                    } else {
                        Tone::Text
                    },
                    s,
                );
            }
            if v.footprint_bytes > 0 {
                l = l.text(format!(" · VM {}", bytes(v.footprint_bytes)));
            }
            match woke {
                Some((w, woken)) => l.text(" · ").then(woke_line(v, w, woken, containers, inv)),
                None => l,
            }
        }
    }
}

/// A wake just seen on the stream, said as every surface says a wake: the whole wait, what it was for, and its
/// parts when the engine woke too. The container's view may not carry the wake yet, so it is given it here.
#[must_use]
pub fn woke_line(
    v: &EngineView,
    w: &WakeView,
    woken: Option<&Container>,
    containers: &[Container],
    inv: &Invocation,
) -> Line {
    let own = woken.map(|c| {
        let mut c = c.clone();
        c.last_wake = Some(w.clone());
        c
    });
    let shown = match &own {
        Some(c) => wake::latest(
            v.last_wake.as_ref().filter(|vm| vm.at_ms <= w.at_ms),
            std::slice::from_ref(c),
        ),
        None => wake::latest(Some(w), &[]),
    };
    shown.map_or_else(Line::new, |s| wake::line(&s, containers, inv, false))
}

/// Said to a key pressed while nothing answers, when it could do nothing.
pub const WHILE_DOWN: &str =
    "the engine does not answer, so nothing can be asked of it: what is shown is as it last said";

/// How long an answer of the engine may take, in milliseconds, before it is said that none comes.
pub const SILENT_MS: u64 = 3000;
/// How long the engine may say nothing while containers run, in milliseconds, before it is asked whether it is there.
pub const MISSED_MS: u64 = 5000;

/// Said while the engine takes what it is asked and does not answer, for `ms` by now; `known`: something of what it said
/// before is on screen.
#[must_use]
pub fn silent(ms: u64, known: bool) -> Line {
    let for_ = crate::format::span(ms);
    let l = Line::of(" ").span(
        Tone::Warn,
        format!("! the engine has not answered for {for_}"),
    );
    match known {
        true => l.text(": this is what it last said"),
        false => l,
    }
}

/// The header before the engine has said anything.
#[must_use]
pub fn reading(inv: &Invocation) -> Line {
    Line::of(format!(" {}   ", inv.program())).dim("reading the engine…")
}

/// The header when nothing answers at the engine's socket: what is wrong, and under it what to type.
#[must_use]
pub fn not_answering(why: &str, inv: &Invocation) -> (Line, Line) {
    (
        Line::of(format!(" {}   ", inv.program()))
            .span(Tone::Warn, "! not answering")
            .text(format!(" · {why}")),
        Line::new()
            .dim(" trying again by itself · ")
            .bright("r")
            .dim(format!(
                " tries now · start it: {} · check: {}",
                inv.cmd("wake"),
                inv.cmd("doctor")
            )),
    )
}

/// The line under the header: how many are awake, asleep and stopped, then what matters in the engine's state:
/// asleep, how long a wake takes; awake with nothing running, when it sleeps; otherwise memory and disk.
#[must_use]
pub fn summary(
    containers: &[Container],
    stats: &[ContainerStatsView],
    engine: Option<&EngineView>,
    disk: Option<&DiskView>,
    (os, now_ms): (Os, u64),
) -> Line {
    let counts = list::counts(containers);
    let l = Line::of(format!(" {}", counts.join(" · ")));
    let gap = "     ";
    let Some(e) = engine else { return l };
    match (e.vm, e.wakes_in_ms, e.sleeps_at_ms) {
        (VmPhase::Asleep, Some(ms), _) => l.text(format!(
            "{gap}wakes in about {} on {}",
            seconds(ms),
            os.this_machine()
        )),
        (VmPhase::Awake, _, Some(at)) if e.running == 0 => l.text(format!(
            "{gap}sleeps in {} unless something runs",
            clock(at.saturating_sub(now_ms))
        )),
        (VmPhase::Awake, _, _) => {
            let held: u64 = stats.iter().map(|s| s.memory_bytes).sum();
            let l = match (held, dozing_holds(containers, stats)) {
                (0, _) => l,
                (held, 0) => l.text(format!("{gap}memory {}", bytes(held))),
                (held, dozing) => l
                    .text(format!("{gap}memory {} ", bytes(held)))
                    .dim(format!("({} dozing)", bytes(dozing))),
            };
            match disk {
                Some(d) if d.reclaimable_bytes > 0 => l
                    .text(format!("{gap}disk {} ", bytes(disk::total(d))))
                    .dim(format!("({} reclaimable)", bytes(d.reclaimable_bytes))),
                Some(d) => l.text(format!("{gap}disk {}", bytes(disk::total(d)))),
                None => l,
            }
        }
        _ => l,
    }
}

/// What the dozing ones hold of the memory in `stats`: a sleep gives it back.
fn dozing_holds(containers: &[Container], stats: &[ContainerStatsView]) -> u64 {
    let dozing = |s: &&ContainerStatsView| {
        let of = containers.iter().find(|c| c.id == s.id);
        of.is_some_and(list::is_dozing)
    };
    stats.iter().filter(dozing).map(|s| s.memory_bytes).sum()
}

/// What stands where the rows would be when there are none: how to make the first, or how to see them again.
#[must_use]
pub fn no_rows(containers: usize, inv: &Invocation) -> Vec<Line> {
    if containers > 0 {
        return vec![Line::new().dim(" Nothing matches the filter. esc clears it.")];
    }
    vec![
        Line::of(" No containers yet."),
        Line::new()
            .dim(" Run one: ")
            .cool(inv.cmd(crate::home::FIRST_RUN)),
    ]
}

/// The filter's line: what is typed, and at its right how much it leaves.
#[must_use]
pub fn filter_count(shown: usize, of: usize) -> String {
    format!("{shown} of {of} · esc clears")
}

/// A key and what it does, as the legend says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// The key as it is written: `w`, `⏎`, `/`.
    pub key: &'static str,
    /// What it does now.
    pub does: String,
}

fn key(key: &'static str, does: impl Into<String>) -> Key {
    Key {
        key,
        does: does.into(),
    }
}

/// The legend under the table: only the keys that can do something now. With the engine asleep, waking it is
/// offered in words and nothing that would wake it by accident; with nothing answering (`answering` is false),
/// trying again; ⏎ on a sleeping container wakes it, by name; on
/// one that is awake and publishes a port it opens the port. `X` clears the `exited` containers when there are
/// any and the selected one has nothing to stop.
#[must_use]
pub fn legend(
    engine: Option<&EngineView>,
    selected: Option<&Container>,
    answering: bool,
    exited: usize,
    here: Here,
) -> Vec<Key> {
    let mut keys = Vec::new();
    let vm = engine.map(|e| e.vm);
    if matches!(vm, Some(VmPhase::Asleep)) {
        keys.push(key("w", "wake the engine"));
    }
    if matches!(vm, Some(VmPhase::Failed)) || !answering {
        keys.push(key("r", "try again"));
    }
    if let (Some(c), Some(_), true) = (selected, engine, answering) {
        match c.phase {
            // A sleeper cannot be woken into an engine that could not wake: the key is not offered.
            ContainerPhase::Asleep if vm != Some(VmPhase::Failed) => {
                keys.push(key("⏎", format!("wake {}", middle(&c.name, NAMED))));
            }
            ContainerPhase::Exited | ContainerPhase::Created => keys.push(key("⏎", "start")),
            // A web server opens in the browser; anything else says how to connect to it.
            ContainerPhase::Running | ContainerPhase::Dozing => match crate::address::of(c, here) {
                Some(a) if a.web => keys.push(key("⏎", format!("open {}", a.shown))),
                Some(_) => keys.push(key("⏎", "how to connect")),
                None => {}
            },
            _ => {}
        }
    }
    if selected.is_some() && answering {
        // The kept log is read without waking anything, so it is offered for a sleeper too.
        keys.push(key("l", "logs"));
        if let Some(does) = selected.and_then(|c| shell_key(c, vm)) {
            keys.push(key("s", does));
        }
        keys.push(key("d", "details"));
        match selected {
            Some(c) if actions::can_stop(c) => {
                if awake(c) && crate::page::can_sleep(c, here) {
                    keys.push(key("z", "sleep"));
                }
                keys.push(key("x", actions::stop_word(c)));
                keys.push(key("R", "restart"));
            }
            Some(c) => {
                if actions::can_end(c) {
                    keys.push(key("x", actions::stop_word(c)));
                }
                keys.push(key("⌫", "remove"));
            }
            None => {}
        }
        if selected.is_some_and(|c| crate::address::of(c, here).is_some()) {
            keys.push(key("c", "copy address"));
        }
    }
    // `X` clears the exited ones: offered when the selected one has nothing to stop, and only when there is
    // something to clear.
    if answering && exited > 0 && !selected.is_some_and(actions::can_stop) {
        keys.push(key("X", format!("clear {exited} stopped")));
    }
    if matches!(vm, Some(VmPhase::Failed)) || !answering {
        keys.push(key("L", "engine log"));
    }
    keys.push(key("/", "filter"));
    keys.push(key(":", "go to"));
    keys.push(key("?", "keys"));
    keys.push(key("q", "quit"));
    keys
}

/// What `s` does for `c` under an engine in state `vm`: [`crate::shell::key`], but a sleeper has no shell while the
/// engine could not wake.
#[must_use]
pub fn shell_key(c: &Container, vm: Option<VmPhase>) -> Option<String> {
    let cannot = c.phase == ContainerPhase::Asleep && vm == Some(VmPhase::Failed);
    crate::shell::key(c).filter(|_| !cannot)
}

/// How long a name may be in a key's words: a longer one would push the other keys off the line.
const NAMED: usize = 28;

/// The keys a legend gives up, first to last, when the window is too narrow for all of them: the ones a person
/// finds without being told.
pub const LEGEND_GIVES_UP: [&str; 6] = ["c", "R", "/", ":", "z", "d"];

/// Whether `c` holds memory now: what a sleep would give back.
fn awake(c: &Container) -> bool {
    matches!(c.phase, ContainerPhase::Running | ContainerPhase::Dozing)
}

/// The key that opens and closes the list of a pull's layers, while a pull is on screen.
#[must_use]
pub fn pull_key(open: bool) -> Key {
    key("p", if open { "hide layers" } else { "pull layers" })
}

/// A pull seen on the stream, as the line of counts says it after them: its mark and [`crate::pull::Pull::line`].
#[must_use]
pub fn pull_line(pull: &crate::pull::Pull) -> Line {
    let mark = pull.mark();
    Line::new().span(mark.tone, format!("{} {}", mark.glyph, pull.line()))
}

/// One layer of a pull, in the list that opens under the line.
#[must_use]
pub fn pull_layer(row: &crate::pull::LayerRow) -> Line {
    Line::new().span(row.tone, format!("   {:<14}{}", row.what, row.state))
}

#[cfg(test)]
#[path = "top_screens_tests.rs"]
mod screens_tests;
#[cfg(test)]
#[path = "top_tests.rs"]
mod tests;
