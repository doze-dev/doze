//! Home's containers (storyboard app-01 to app-04): the Containers section as rows of the shape a stack's row
//! has, each stack's "Made of", the engine on the machine line, the head's two counts and its one figure.

use doze_containers_client::control::{ContainerView, VmPhase};
use doze_containers_view::machine::{self, Seen};
use doze_containers_view::{Line, Os, Tone, home};
use doze_display as words;
use serde::Serialize;

use super::state::EngineState;
use crate::library::{Addr, Bit, LibStack, Library};

/// The addresses a row shows before it says how many more there are.
const SHOWN: usize = 1;

/// Home's two sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    /// From a doze.hcl.
    #[default]
    Stacks,
    /// Run with docker or compose.
    Containers,
}

/// The engine on the machine line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineLine {
    /// `g` awake, `z` asleep, `b` on its way, `r` it could not wake.
    pub dot: &'static str,
    /// `containers engine awake 41m · 1.1 GB · sleeps when idle`.
    pub text: String,
}

impl EngineLine {
    /// Whether Home's Machine line says it: only when something is wrong (it could not wake, or it warns). Awake,
    /// asleep or on its way, Home's Containers section and the status line already say it.
    #[must_use]
    pub fn on_machine_line(&self) -> bool {
        matches!(self.dot, "r" | "y")
    }
}

/// A tone as a Library row's dot.
pub(crate) fn dot(tone: Tone) -> &'static str {
    match tone {
        Tone::Good => "g",
        Tone::Bad => "r",
        Tone::Warn => "y",
        Tone::Cool => "b",
        Tone::Dim | Tone::Text | Tone::Bright => "z",
    }
}

/// A view line as a Library row's toned runs.
pub(crate) fn bits(line: &Line) -> Vec<Bit> {
    line.0
        .iter()
        .map(|s| Bit {
            text: s.text.clone(),
            tone: match s.tone {
                Tone::Good => "ok",
                Tone::Bad => "bad",
                Tone::Warn => "warn",
                Tone::Cool => "cool",
                Tone::Dim => "dim",
                Tone::Text | Tone::Bright => "",
            },
        })
        .collect()
}

/// What a stack is made of, from its own instances' kinds: `4 modules · 9 apps · 1 service · 1 container` (tasks
/// aside), and how many containers it shares with others: `2 shared`.
pub fn made_of<'a>(kinds: impl Iterator<Item = &'a words::Kind>, shared: usize) -> String {
    let (mut modules, mut apps, mut services, mut containers) = (0usize, 0usize, 0usize, 0usize);
    for k in kinds {
        match k {
            words::Kind::Module | words::Kind::Unspecified => modules += 1,
            words::Kind::App => apps += 1,
            words::Kind::Service | words::Kind::Other => services += 1,
            words::Kind::Container => containers += 1,
            // A `use` is the shared stack's container, and counted there.
            words::Kind::Task | words::Kind::Use => {}
        }
    }
    let part = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    [
        part(modules, "module", "modules"),
        part(apps, "app", "apps"),
        part(services, "service", "services"),
        part(containers, "container", "containers"),
        part(shared, "shared", "shared"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

fn row(r: &home::HomeRow, any_awake: bool) -> LibStack {
    let mut addresses: Vec<Addr> = r
        .addresses
        .iter()
        .map(|a| Addr {
            text: a.clone(),
            up: any_awake,
            ..Addr::default()
        })
        .collect();
    let more = addresses.len().saturating_sub(SHOWN);
    addresses.truncate(SHOWN);
    LibStack {
        key: format!("containers:{}", r.name),
        name: r.name.clone(),
        dir: r.sub.clone(),
        running: true,
        live: true,
        dot: dot(r.mark.tone),
        fig: bits(&r.running),
        sub: r.memory.clone(),
        addresses,
        more,
        when: r.last.clone(),
        made: r.made_of.clone(),
        ..LibStack::default()
    }
}

fn awake_bytes(containers: &[ContainerView]) -> u64 {
    containers.iter().filter_map(|c| c.memory_bytes).sum()
}

/// What the engine holds now: its VM while awake (which holds its containers), its daemon alone otherwise.
pub(crate) fn engine_bytes(e: &EngineState) -> u64 {
    e.engine.as_ref().map_or(0, |v| match v.vm {
        VmPhase::Awake if v.footprint_bytes > 0 => v.footprint_bytes,
        VmPhase::Awake => awake_bytes(&e.containers),
        _ => v.daemon_bytes.unwrap_or(0),
    })
}

/// Everything doze runs, resident: the stacks' instances and the engine (its VM while awake, which holds its
/// containers; its daemon alone while asleep).
fn total(lib: &Library, e: &EngineState) -> String {
    let stacks: u64 = lib.stacks.iter().map(|s| s.ram).sum();
    let engine = engine_bytes(e);
    if stacks + engine == 0 {
        return String::new();
    }
    // The engine's words for bytes, as the doors and the engine's corner say them (7.9 MB, not 8 MB).
    doze_containers_view::format::bytes(stacks + engine)
}

/// Fills the Library's containers side from the engine's state, as of `now_ms`: the section's rows (or its
/// quiet line), each stack's container count after its "Made of", the engine on the machine line, the total,
/// and which section comes first (the used one).
pub fn fill(lib: &mut Library, e: &EngineState, now_ms: u64) {
    let home_dir = words::home();
    let rows = home::rows(
        &e.containers,
        now_ms,
        home::At {
            home: home_dir.as_deref(),
            fronted: e.fronted,
        },
    );
    lib.containers = rows
        .iter()
        .map(|r| row(r, r.mark.tone == Tone::Good))
        .collect();
    lib.containers_counts = home::counts(&e.containers).unwrap_or_default();
    lib.containers_quiet = if lib.containers.is_empty() {
        home::quiet(e.engine.as_ref())
    } else {
        String::new()
    };
    lib.containers_day_one = home::day_one(e.engine.as_ref());
    if lib.stacks.is_empty() {
        // The getting-started steps speak of a stack alone. With no stack, Home is two equal cards (day one) or
        // the containers' side first with the stacks' quiet line under it: the steps wait until a stack is opened.
        lib.steps.clear();
    }
    for st in &mut lib.stacks {
        if let Some(n) = home::made_of(&e.containers, &st.name) {
            st.made = if st.made.is_empty() {
                n
            } else {
                format!("{} · {n}", st.made)
            };
        }
    }
    lib.engine = e.engine.as_ref().map(|v| {
        let said = machine::line(
            v,
            &Seen {
                now_ms,
                waking_for_ms: e.waking_since_ms.map(|t| now_ms.saturating_sub(t)),
                os: Os::here(),
            },
        );
        EngineLine {
            dot: dot(said.mark.tone),
            text: format!("{} {}", machine::SUBJECT, said.text),
        }
    });
    lib.total = total(lib, e);
    lib.first = if lib.stacks.is_empty() && !lib.containers.is_empty() {
        Section::Containers
    } else {
        Section::Stacks
    };
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
