//! Home's four tiles: what runs now and what it costs, what sleeps ready for use, what woke today, the containers.
//! Every figure is a measured one; one that is not known yet is left out, never estimated.

use doze_containers_client::control::VmPhase;
use doze_containers_view::format::bytes;
use doze_containers_view::machine;
use doze_display::{self as words, Kind, Look};

use super::kept;
use super::wakes::{Day, took};
use crate::containers::status::{DockerSaid, Own};
use crate::containers::{EngineState, Reach};
use crate::page::time::Zone;
use crate::view::StackView;

/// Who holds a share of "Running now".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Stacks,
    App,
    Engine,
}

/// One share of "Running now": `stacks 438 MB`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub holder: Holder,
    pub bytes: u64,
    pub said: String,
}

/// Running now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Running {
    /// `705 MB`; empty until the stacks' awake services are measured.
    pub total: String,
    /// `2.3% CPU`: the stacks' and the app's (the engine's is not measured); empty until both are.
    pub cpu: String,
    pub parts: Vec<Part>,
    /// `shared containers are counted once`, while a stack shares one.
    pub note: String,
    /// `shop had 552 MB`, of one that does not answer.
    pub was: String,
}

/// Asleep, ready on use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Asleep {
    pub count: String,
    /// `asleep · 2 of them containers`.
    pub sub: String,
    /// `1.9 GB`, only when every asleep one's last-run memory is known.
    pub free: Option<String>,
    /// The tile in one line, while Needs you leads: `about 1.9 GB kept free`, else `sub`.
    pub line: String,
    /// Where they sleep, while a shared container is among them: `5 in shop · shared valkey-9`.
    pub at: String,
}

/// The full tile's sentence around the figure kept free: "About 1.9 GB stays free until something connects."
pub const FREE_SAID: (&str, &str) = ("About", "stays free until something connects.");

/// Woken today.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Woken {
    /// `Woken today`, or `Woken since 14:05` when the kept events start later.
    pub title: String,
    pub count: String,
    /// `times · median 38 ms`.
    pub sub: String,
    pub bars: Vec<u32>,
    /// The first bar's time: `00:00`, or the `since`.
    pub from: String,
}

/// Containers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Containers {
    pub count: String,
    /// `asleep · engine asleep 1h 15m`.
    pub sub: String,
    /// `Engine costs 13 MB until one runs. Wakes in 0.9 s.`
    pub line: String,
    /// Where docker points, when it matters (`status::docker_matters`).
    pub docker: Option<DockerSaid>,
    /// `1 shared by market and shop`.
    pub shared: String,
}

/// The four.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tiles {
    pub running: Running,
    pub asleep: Asleep,
    pub woken: Woken,
    pub containers: Containers,
}

impl Tiles {
    /// Says what the stacks had that do not answer: it is in no figure, as it is not known to be so now.
    pub(super) fn say_silent(&mut self, silent: &[StackView]) {
        let who = match silent {
            [] => return,
            [one] => super::name_of(one),
            many => format!("{} stacks", many.len()),
        };
        if let Some((had, _)) = stacks_cost(silent) {
            let had = format!("{who} had {}", bytes(had));
            self.running.was.clone_from(&had);
        }
        let n: usize = silent.iter().map(|s| kept::asleep(s).len()).sum();
        if n > 0 {
            let were = if n == 1 { "was" } else { "were" };
            let said = format!("{n} in {who} {were} {}", Look::Asleep.word());
            let nothing = self.asleep.count == "None";
            for line in [&mut self.asleep.sub, &mut self.asleep.line] {
                *line = match nothing {
                    true => said.clone(),
                    false => format!("{line} · {said}"),
                };
            }
        }
    }
}

fn cpu(p: f64) -> String {
    let p = if p.is_finite() { p.max(0.0) } else { 0.0 };
    if p < 10.0 {
        format!("{p:.1}% CPU")
    } else {
        format!("{p:.0}% CPU")
    }
}

/// The stacks' resident memory and CPU, less their containers' memory, which is in the engine's part; or `None` while an awake service has not been measured yet.
fn stacks_cost(stacks: &[StackView]) -> Option<(u64, f64)> {
    let (mut ram, mut cpu) = (0u64, 0f64);
    for st in stacks.iter().filter(|s| s.running) {
        let snap = st.words();
        for (wire, i) in st.instances.iter().zip(&snap.instances) {
            if !i.counts() || !words::awake_now(i) {
                continue;
            }
            if i.kind == Kind::Container {
                cpu += wire.cpu.max(0.0);
                continue;
            }
            if wire.ram <= 0 {
                return None;
            }
            ram += u64::try_from(wire.ram).unwrap_or(0);
            cpu += wire.cpu.max(0.0);
        }
    }
    Some((ram, cpu))
}

/// Running now, from the stacks' live meters, the app's own reading and the engine's.
#[must_use]
pub fn running(stacks: &[StackView], own: Own, e: &EngineState) -> Running {
    let mut out = Running::default();
    let measured = stacks_cost(stacks);
    let engine = e
        .engine
        .is_some()
        .then(|| crate::containers::engine_bytes(e));
    let mut parts = Vec::new();
    // No stack up: the part is left out, not said as "stacks 0 B".
    if let Some((b, _)) = measured.filter(|_| stacks.iter().any(|s| s.running)) {
        parts.push((Holder::Stacks, "stacks", b));
    }
    if let Some(b) = own.bytes {
        parts.push((Holder::App, "the app", b));
    }
    if let Some(b) = engine {
        parts.push((Holder::Engine, "engine", b));
    }
    out.parts = parts
        .into_iter()
        .map(|(holder, w, b)| Part {
            holder,
            bytes: b,
            said: format!("{w} {}", bytes(b)),
        })
        .collect();
    if measured.is_some() && own.bytes.is_some() {
        out.total = bytes(out.parts.iter().map(|p| p.bytes).sum());
    }
    if let (Some((_, s)), Some(a)) = (measured, own.cpu) {
        out.cpu = cpu(s + a);
    }
    out
}

/// Asleep, ready on use: the running stacks' asleep services and the asleep containers outside stacks.
#[must_use]
pub fn asleep(stacks: &[StackView], e: &EngineState) -> Asleep {
    let mut n = 0usize;
    let mut containers = 0usize;
    let mut free: Option<u64> = Some(0);
    for st in stacks {
        let names = kept::asleep(st);
        n += names.len();
        containers += names.iter().filter(|(_, k)| *k == Kind::Container).count();
        for (name, _) in &names {
            free = free.zip(kept::last_run(st, name)).map(|(a, b)| a + b);
        }
    }
    for c in kept::asleep_outside(&e.containers) {
        n += 1;
        containers += 1;
        free = free.zip(c.last_memory_bytes).map(|(a, b)| a + b);
    }
    let up = stacks.iter().any(|s| s.running) || !e.containers.is_empty();
    let sub = match (n, containers) {
        (0, _) if up => "everything is awake".to_owned(),
        (0, _) => "nothing is up".to_owned(),
        (_, 0) => Look::Asleep.word().to_owned(),
        (n, c) if n == c => format!(
            "{} · all {}",
            Look::Asleep.word(),
            count(c, "container", "containers")
        ),
        (_, 1) => format!("{} · 1 of them a container", Look::Asleep.word()),
        (_, c) => format!("{} · {c} of them containers", Look::Asleep.word()),
    };
    let free = free.filter(|b| n > 0 && *b > 0).map(bytes);
    Asleep {
        count: if n == 0 {
            "None".to_owned()
        } else {
            n.to_string()
        },
        line: free
            .as_ref()
            .map_or_else(|| sub.clone(), |f| format!("about {f} kept free")),
        sub,
        free,
        at: String::new(),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Woken today (or since the kept events start).
#[must_use]
pub fn woken(d: &Day, zone: Zone, any_up: bool) -> Woken {
    let since = zone.hm(d.from);
    let sub = match (d.count, d.median) {
        // A stopped stack's journal is not read: with none up, "nothing woke" would not be known.
        (0, _) if !any_up => "no stack is up".to_owned(),
        (0, _) | (_, None) => "nothing woke".to_owned(),
        (1, Some(m)) => format!("time · in {}", took(m)),
        (_, Some(m)) => format!("times · median {}", took(m)),
    };
    Woken {
        title: if d.whole {
            "Woken today".to_owned()
        } else {
            format!("Woken since {since}")
        },
        count: d.count.to_string(),
        sub,
        bars: d.bars.clone(),
        from: since,
    }
}

/// The containers tile: how many the engine holds, its state, what it costs and how fast it wakes, where docker
/// points.
#[must_use]
pub fn containers(e: &EngineState, docker: Option<&DockerSaid>, now_ms: u64) -> Containers {
    let Some(v) = &e.engine else {
        let (count, sub, line) = match e.reach {
            Reach::Unknown | Reach::Connected => ("…", "looking for the engine", ""),
            Reach::NoEngine => (
                "None",
                "the engine is not set up",
                "Set it up from the Containers tab.",
            ),
            Reach::Stopped => (
                "None",
                "the engine is not running",
                "It starts when a container is run.",
            ),
            Reach::Lost => ("…", "the engine does not answer", ""),
        };
        return Containers {
            count: count.to_owned(),
            sub: sub.to_owned(),
            line: line.to_owned(),
            ..Containers::default()
        };
    };
    let pill = machine::pill(v, now_ms).text;
    let held = crate::containers::vitals::counts(e);
    let sub = if held.is_empty() {
        format!("none yet · engine {pill}")
    } else {
        format!("{held} · engine {pill}")
    };
    let cost = match v.vm {
        VmPhase::Asleep => v
            .daemon_bytes
            .map(|b| format!("Engine costs {} until one runs.", bytes(b))),
        VmPhase::Awake if v.footprint_bytes > 0 => Some(format!(
            "Engine holds {} while awake.",
            bytes(v.footprint_bytes)
        )),
        _ => None,
    };
    let wakes = v
        .wakes_in_ms
        .filter(|_| v.vm != VmPhase::Awake)
        .map(|ms| format!("Wakes in {}.", took(std::time::Duration::from_millis(ms))));
    Containers {
        count: crate::containers::Census::of(e).all.to_string(),
        sub,
        line: [cost, wakes]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" "),
        docker: docker.cloned(),
        shared: String::new(),
    }
}
