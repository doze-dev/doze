//! The window's two first tabs, Home and Containers (owner, 2026-12-11: direction D, after C's two doors): which
//! one shows (kept as `homeDoor`), and what each side holds and costs, as the title bar's total says it split.
//! Every figure is one the Library or the engine already reports, and each says what it is: the stacks' resident
//! memory; the engine's VM while it is awake (the containers live in it), or its daemon alone while it sleeps,
//! never called the VM.

use doze_display as words;
use serde::Serialize;

use super::state::EngineState;
use crate::library::Library;

/// One of Home's two doors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Door {
    /// The stacks of the doze.hcl files doze knows.
    #[default]
    Stacks,
    /// Every container the engine holds: in a stack, in a Compose project, or on its own.
    Containers,
}

impl Door {
    /// The word kept in the preferences and said in a link.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Door::Stacks => "stacks",
            Door::Containers => "containers",
        }
    }

    /// The door a kept word names.
    #[must_use]
    pub fn parse(word: &str) -> Option<Door> {
        match word {
            "stacks" => Some(Door::Stacks),
            "containers" => Some(Door::Containers),
            _ => None,
        }
    }
}

/// What a door says.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct DoorSays {
    /// `Stacks`, `Containers`.
    pub title: &'static str,
    /// `2 stacks · 1 up`, `7 containers · 5 awake · 2 asleep`.
    pub line: String,
    /// What the figure is: `resident`, `engine awake`, `engine asleep`.
    pub what: String,
    /// `536 MB`, `1.1 GB`; empty when there is nothing to say.
    pub figure: String,
}

/// The two doors and the bar under them.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Doors {
    pub stacks: DoorSays,
    pub containers: DoorSays,
    /// The stacks' share of the bar, 0 to 1; `None` while nothing holds anything (the bar is empty).
    pub share: Option<f32>,
}

fn held(bytes: u64) -> String {
    if bytes == 0 {
        "0 MB".to_owned()
    } else {
        doze_containers_view::format::bytes(bytes)
    }
}

/// `7 containers · 5 awake · 2 asleep`, or `none yet`.
fn containers_line(e: &EngineState) -> String {
    let census = super::Census::of(e);
    let n = census.all;
    if n == 0 {
        return "none yet".to_owned();
    }
    // The Containers tab's words, with no "0 awake": a door says what there is.
    let parts: Vec<String> = census
        .counts()
        .into_iter()
        .filter(|p| !p.starts_with("0 "))
        .collect();
    let asleep = words::Look::Asleep.word();
    let counts = if parts.len() == 1 && parts.first().is_some_and(|p| *p == format!("{n} {asleep}"))
    {
        format!("all {asleep}")
    } else {
        parts.join(" · ")
    };
    format!(
        "{n} container{} · {counts}",
        words::plural(u64::try_from(n).unwrap_or(u64::MAX))
    )
}

/// What the engine's figure is, and the figure.
fn engine_says(e: &EngineState) -> (String, String) {
    let Some(v) = &e.engine else {
        return (
            format!("engine {}", super::vitals::absent(e).0),
            String::new(),
        );
    };
    let what = format!("engine {}", doze_containers_view::engine::state_word(v.vm));
    let bytes = super::home::engine_bytes(e);
    // In the engine's own words for bytes, as its corner and the machine line say them (7.9 MB, not 8 MB).
    let figure = if bytes == 0 {
        String::new()
    } else {
        doze_containers_view::format::bytes(bytes)
    };
    (what, figure)
}

/// The doors for `lib` (already filled) and the engine's state.
#[must_use]
pub fn doors(lib: &Library, e: &EngineState) -> Doors {
    let stacks_bytes: u64 = lib.stacks.iter().map(|s| s.ram).sum();
    let engine_bytes = if e.engine.is_some() {
        super::home::engine_bytes(e)
    } else {
        0
    };
    let (what, figure) = engine_says(e);
    let all = stacks_bytes.saturating_add(engine_bytes);
    #[allow(clippy::cast_precision_loss)] // WHY: a share of a bar drawn a few hundred pixels wide
    let share = (all > 0).then(|| stacks_bytes as f32 / all as f32);
    Doors {
        stacks: DoorSays {
            title: "Stacks",
            line: lib.counts.clone(),
            what: if lib.stacks.is_empty() {
                String::new()
            } else {
                "resident".to_owned()
            },
            figure: if lib.stacks.is_empty() {
                String::new()
            } else {
                held(stacks_bytes)
            },
        },
        containers: DoorSays {
            title: "Containers",
            line: containers_line(e),
            what,
            figure,
        },
        share,
    }
}

/// The door Home opens on when none is remembered: Stacks, unless there are none and containers there are.
#[must_use]
pub fn first(lib: &Library, e: &EngineState) -> Door {
    if lib.stacks.is_empty() && !e.containers.is_empty() {
        Door::Containers
    } else {
        Door::Stacks
    }
}

/// The title bar's total, split: `Stacks 180 MB resident · Containers 1.1 GB, engine awake`.
#[must_use]
pub fn split(d: &Doors) -> String {
    let side = |title: &str, s: &DoorSays| match (s.figure.is_empty(), s.what.is_empty()) {
        (true, true) => format!("{title} nothing"),
        (true, false) => format!("{title} nothing, {}", s.what),
        (false, true) => format!("{title} {}", s.figure),
        (false, false) => format!("{title} {}, {}", s.figure, s.what),
    };
    format!(
        "{} · {}",
        side("Stacks", &d.stacks),
        side("Containers", &d.containers)
    )
}

#[cfg(test)]
#[path = "doors_tests.rs"]
mod tests;
