//! Home, direction A ("Pulse"): a live sentence of how things stand, four tiles (what runs and
//! costs, what sleeps ready, what woke today, the containers), Needs you (leading the page when something does),
//! the stacks as cards, and the last events. Every word is said here; the app draws it. Nothing is shown that is not
//! measured: a figure not known yet is left out.

pub mod bar;
pub mod cards;
pub mod empty;
mod head;
pub mod kept;
mod shared;
pub mod tiles;
pub mod wakes;

use std::path::Path;
use std::time::SystemTime;

use doze_display::Tone;

pub use bar::{Bar, Goes, Seg, bar};
pub use cards::{Card, Cell};
pub use empty::{Empty, Mac, MacOffer, MacStep, Mark, Way, WayCard};
pub use head::Head;
pub use shared::Once;
pub use tiles::{Tiles, Woken};
pub use wakes::Recent;

use crate::attention::{Attention, Item};
use crate::containers::EngineState;
use crate::containers::first_run::Step;
use crate::containers::status::{Own, StatusLine};
use crate::library::Library;
use crate::page::time::Zone;
use crate::view::StackView;

/// How many events Recent lists.
pub const RECENT: usize = 7;

/// A stack's name as Home says it: its own, or its folder's.
pub(crate) fn name_of(st: &StackView) -> String {
    if st.name.is_empty() {
        Path::new(&st.dir)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        st.name.clone()
    }
}

/// A machine check as a chip under "Nothing needs you".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub text: String,
    pub tone: Tone,
}

/// An item of Needs you, and the program's own line when its failure carried one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub item: Item,
    /// The last line the program wrote before it failed (`last_error`'s lines after doze's own), quoted as said.
    pub quote: Option<String>,
}

/// The program's own last line for an item about one instance: its daemon keeps the failure as doze's sentence
/// followed by what the program wrote.
fn quote(item: &Item, stacks: &[StackView]) -> Option<String> {
    // A module's condition is about a running instance: an earlier failure's last line is not its words.
    if item.instance.is_empty() || item.kind == "health" {
        return None;
    }
    let st = stacks.iter().find(|s| name_of(s) == item.stack)?;
    let v = st.instances.iter().find(|v| v.name == item.instance)?;
    let line = v
        .last_error
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .last()?;
    (!item.detail.contains(line)).then(|| line.to_owned())
}

/// Home.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pulse {
    pub head: Head,
    /// What needs the person, red first: Home leads with these when there are any.
    pub needs: Vec<Need>,
    pub tiles: Tiles,
    pub cards: Vec<Card>,
    /// The machine's checks and where docker points, as chips, while nothing needs the person.
    pub checks: Vec<Chip>,
    pub recent: Vec<Recent>,
    /// What Recent says with no event: a stopped stack's journal is not read, so with none up it says so.
    pub recent_none: &'static str,
    pub empty: Option<Empty>,
    /// This Mac's checklist, on the first run.
    pub mac: Mac,
    pub ways: Vec<WayCard>,
    /// The first run's terminal: real commands, each with what it does.
    pub example: Vec<(String, String)>,
}

/// What Home is made from.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub stacks: &'a [StackView],
    /// doze's own daemon for the shared containers (`crate::Hub::sharing`): read for what they are and did, never
    /// said as a stack.
    pub sharing: Option<&'a StackView>,
    /// The Library, as the rest of the app says each stack.
    pub lib: &'a Library,
    pub engine: &'a EngineState,
    pub attention: &'a Attention,
    pub own: Own,
    pub line: &'a StatusLine,
    /// The first-run steps the app performs.
    pub first: &'a [Step],
    pub now: SystemTime,
    pub now_ms: u64,
    pub zone: Zone,
}

fn chips(f: &Facts<'_>) -> Vec<Chip> {
    let mut out: Vec<Chip> = f
        .lib
        .machine
        .iter()
        .map(|c| Chip {
            text: c.name.clone(),
            tone: if c.off {
                Tone::Dim
            } else if !c.ok {
                Tone::Bad
            } else if c.attention {
                Tone::Warn
            } else {
                Tone::Good
            },
        })
        .collect();
    if let Some(d) = &f.line.docker {
        out.push(Chip {
            text: d.text.clone(),
            tone: if d.calm { Tone::Good } else { Tone::Warn },
        });
    }
    out
}

/// The tiles, but for what woke.
fn figures(f: &Facts<'_>, once: &Once<'_>) -> Tiles {
    // What one that does not answer has now is not known: the figures leave it out, and say what it had.
    let (silent, answer): (Vec<StackView>, Vec<StackView>) =
        f.stacks.iter().cloned().partition(|s| s.daemon_lost(f.now));
    let mut four = Tiles {
        running: tiles::running(&answer, f.own, f.engine),
        asleep: tiles::asleep(&answer, f.engine),
        woken: Woken::default(),
        containers: tiles::containers(f.engine, f.line.docker.as_ref(), f.now_ms),
    };
    once.count_running(&mut four.running);
    once.count_asleep(&mut four.asleep, &answer);
    four.say_silent(&silent);
    once.say_containers(&mut four.containers);
    four
}

/// Home, as of the facts.
#[must_use]
pub fn pulse(f: &Facts<'_>) -> Pulse {
    let once = Once::new(f.sharing, f.stacks, &f.engine.containers);
    let day = wakes::day(f.stacks, once.wakes(), f.now, f.zone);
    let mut four = figures(f, &once);
    let cards = f
        .lib
        .stacks
        .iter()
        .filter_map(|row| {
            let st = f
                .stacks
                .iter()
                .find(|s| *s.key.dir().to_string_lossy() == row.key)?;
            Some(cards::card(row, st, f.now))
        })
        .collect();
    let up = f.stacks.iter().filter(|s| s.running).count();
    four.woken = tiles::woken(&day, f.zone, up > 0);
    let empty = empty::empty(f.stacks.len(), up, f.engine.containers.len());
    let first_run = empty == Some(Empty::FirstRun);
    let invite = crate::containers::glance::invite(f.engine.here);
    Pulse {
        head: head::head(
            f.attention,
            (f.stacks, once.awake()),
            day.last.as_ref(),
            f.now,
        ),
        needs: f
            .attention
            .items
            .iter()
            .filter(|i| !i.fixed)
            .map(|i| Need {
                item: i.clone(),
                quote: quote(i, f.stacks),
            })
            .collect(),
        tiles: four,
        cards,
        checks: chips(f),
        recent: wakes::recent(
            f.stacks,
            once.recent(f.now, f.zone),
            (f.now, f.zone),
            RECENT,
        ),
        recent_none: if up > 0 {
            "Nothing yet. Wakes, sleeps and crashes are listed here as they happen."
        } else {
            "Wakes, sleeps and crashes are listed here while a stack is up."
        },
        empty,
        mac: if first_run {
            empty::mac(f.first, &f.lib.machine)
        } else {
            Mac::default()
        },
        ways: empty::ways(&invite, f.engine.engine.is_some()),
        example: empty::example(&invite, f.engine.engine.is_some()),
    }
}

#[cfg(test)]
mod tests;
