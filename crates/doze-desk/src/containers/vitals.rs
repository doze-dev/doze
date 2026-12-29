//! The engine's corner at the foot of the Containers tab's side list ("the VM metrics in the bottom left"): how the
//! engine stands in one word and a clock, what the VM holds now and over the last minutes,
//! the CPU its containers use, what it keeps on disk, and a pull in flight. How many containers are awake is the
//! status line's, just under it.
//!
//! Every figure is one the engine reports: the VM's footprint (`engine.status`), each running container's CPU
//! (the `stats` stream, summed: the VM's own CPU is not reported, so the line says "containers"), the disk
//! (`disk.usage`). While the VM sleeps the corner says what the engine costs then (the daemon alone) and how long
//! a wake takes: the daemon's bytes are another figure, so no chart is drawn under them.

use doze_containers_client::control::VmPhase;
use doze_containers_view::format::{bytes, clock, seconds, took};
use doze_containers_view::machine::{self, Seen};
use doze_containers_view::{Invocation, Os, wake, who};

use super::home::dot;
use super::state::{EngineState, Reach};

/// How many readings a chart keeps: two minutes at the meters' two seconds.
pub const KEPT: usize = 60;
/// How long a finished pull's line stays.
pub const PULL_SHOWN_MS: u64 = 5_000;

/// The VM's figures over time, oldest first: one reading per `stats` sample while it is awake.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VmSeries {
    /// Its footprint, bytes.
    pub mem: Vec<f64>,
    /// Its containers' CPU together, percent of one core.
    pub cpu: Vec<f64>,
}

impl VmSeries {
    /// Adds one reading, dropping the oldest past [`KEPT`].
    pub fn push(&mut self, mem: f64, cpu: f64) {
        for (v, x) in [(&mut self.mem, mem), (&mut self.cpu, cpu)] {
            v.push(x);
            if v.len() > KEPT {
                v.remove(0);
            }
        }
    }
}

/// One figure of the corner: its name, its value, and the chart under it (empty: no chart).
#[derive(Debug, Clone, PartialEq)]
pub struct Meter {
    /// `Memory`, `CPU`, `Disk`.
    pub k: &'static str,
    /// `1.1 GB`, `12%`, `14 GB`.
    pub v: String,
    /// The readings, oldest first.
    pub points: Vec<f64>,
    /// The chart's floor and ceiling.
    pub lo: f64,
    pub hi: f64,
}

/// The corner.
#[derive(Debug, Clone, PartialEq)]
pub struct Vitals {
    /// The engine's dot: `g`, `z`, `b`, `r`.
    pub dot: &'static str,
    /// `awake 41m`, `asleep 5h`, `waking · agent`, `could not wake · at boot`.
    pub state: String,
    /// `woke in 431 ms`, `empty · sleeps in 29:58`, `wakes in about 0.4 s`, `the Mac was short of memory`.
    pub note: String,
    /// Memory, CPU, Disk: what is known.
    pub meters: Vec<Meter>,
    /// A pull in flight or just ended: its dot and line (`pulling redis:8 · 2 of 6 layers`).
    pub pull: Option<(&'static str, String)>,
}

/// A share of a core as the corner writes it: `0.3%` under ten, `14%` above.
fn pct(p: f64) -> String {
    let p = if p.is_finite() { p.max(0.0) } else { 0.0 };
    if p < 10.0 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

/// With no engine's view: its state and what starts it (or when it was removed), in doze-containers-view's words.
#[must_use]
pub fn absent(e: &EngineState) -> (&'static str, String) {
    use doze_containers_view::home::{
        NOT_RUNNING, NOT_SET_UP, STARTS_ON_RUN, UNINSTALLED, removed_on,
    };
    // Uninstalled on purpose: said so, with the day, whatever is left of it.
    if let Some(gone) = &e.uninstalled {
        return (UNINSTALLED, removed_on(&gone.day()));
    }
    // Before the first look (an instant) it is said as it was: not running.
    match e.reach {
        Reach::NoEngine => (NOT_SET_UP, String::new()),
        Reach::Unknown | Reach::Connected | Reach::Stopped | Reach::Lost => {
            (NOT_RUNNING, STARTS_ON_RUN.to_owned())
        }
    }
}

/// With no engine's view, whether the way on is Set up (nothing set up, or uninstalled on purpose) rather than the
/// Containers tab.
#[must_use]
pub fn needs_set_up(e: &EngineState) -> bool {
    e.reach == Reach::NoEngine || e.uninstalled.is_some()
}

fn state(e: &EngineState, now_ms: u64) -> (&'static str, String) {
    let Some(v) = &e.engine else {
        return ("z", absent(e).0.to_owned());
    };
    if let Some(silent) = e.silence(now_ms) {
        return ("y", silent);
    }
    let pill = machine::pill(v, now_ms);
    let text = match v.vm {
        VmPhase::Awake | VmPhase::Asleep => pill.text,
        // The step alone: a slow wake's words go on the line under it, as the column is narrow.
        VmPhase::Waking => {
            let word = doze_containers_view::engine::state_word(VmPhase::Waking);
            v.step
                .as_ref()
                .map_or_else(|| word.to_owned(), |s| format!("{word} · {s}"))
        }
        _ => {
            let seen = Seen {
                now_ms,
                waking_for_ms: None,
                os: Os::here(),
            };
            machine::line(v, &seen).text
        }
    };
    (dot(pill.mark.tone), text)
}

fn note(e: &EngineState, now_ms: u64) -> String {
    let Some(v) = &e.engine else {
        return absent(e).1;
    };
    if e.hangs_since.is_some() {
        return "this is what it said last".to_owned();
    }
    match v.vm {
        VmPhase::Awake => {
            if let Some(w) = v.last_wake.as_ref().filter(|w| wake::fresh(w, now_ms)) {
                return format!("woke in {}", took(w.took_ms));
            }
            match (v.running, v.sleeps_at_ms) {
                (0, Some(at)) => format!("empty · sleeps in {}", clock(at.saturating_sub(now_ms))),
                (0, None) => "empty".to_owned(),
                _ => doze_containers_view::machine::idle_word(v.warm_secs).to_owned(),
            }
        }
        VmPhase::Asleep => who::slept_because(v, &Invocation::DOZE, Os::here())
            .or_else(|| {
                v.wakes_in_ms
                    .map(|ms| format!("wakes in about {}", seconds(ms)))
            })
            .unwrap_or_else(|| "wakes when a container is used".to_owned()),
        // Past a second a wait has words (moves-03): how long a wake usually takes here.
        VmPhase::Waking => match (e.waking_since_ms, v.wakes_in_ms) {
            (Some(t), Some(ms)) if now_ms.saturating_sub(t) >= machine::WORDS_AFTER_MS => {
                format!("usually {} on {}", seconds(ms), Os::here().this_machine())
            }
            _ => String::new(),
        },
        VmPhase::Stopping | VmPhase::Failed => String::new(),
    }
}

#[allow(clippy::cast_precision_loss)] // WHY: bytes on a small chart; f64 holds 2^53 exactly
fn meters(e: &EngineState) -> Vec<Meter> {
    let mut out = Vec::new();
    let awake = e.engine.as_ref().is_some_and(|v| v.vm == VmPhase::Awake);
    let s = &e.vm;
    if let Some(v) = &e.engine {
        // Two different figures, named apart: the VM's footprint while it runs, the daemon alone while it sleeps.
        let held = match v.vm {
            VmPhase::Awake => Some(v.footprint_bytes)
                .filter(|b| *b > 0)
                .map(|b| ("VM memory", b)),
            VmPhase::Asleep => v.daemon_bytes.map(|b| ("Engine asleep", b)),
            _ => None,
        };
        if let Some((k, b)) = held {
            let mem = if awake { s.mem.clone() } else { Vec::new() };
            let top = mem.iter().copied().fold(b as f64, f64::max);
            let floor = mem.iter().copied().fold(b as f64, f64::min);
            out.push(Meter {
                k,
                v: bytes(b),
                points: mem,
                // A VM holds most of its memory all along: the chart is of how it moves, from a little under its least.
                lo: floor * 0.8,
                hi: top * 1.05,
            });
        }
        if awake && let Some(now) = s.cpu.last() {
            let hi = s.cpu.iter().copied().fold(10.0, f64::max) * 1.2;
            out.push(Meter {
                k: "Containers' CPU",
                v: pct(*now),
                points: s.cpu.clone(),
                lo: 0.0,
                hi,
            });
        }
    }
    if let Some(d) = &e.disk {
        out.push(Meter {
            k: "Disk",
            v: bytes(doze_containers_view::disk::total(d)),
            points: Vec::new(),
            lo: 0.0,
            hi: 0.0,
        });
    }
    out
}

fn pull(e: &EngineState, now_ms: u64) -> Option<(&'static str, String)> {
    let p = &e.pull_shown(now_ms, PULL_SHOWN_MS)?.pull;
    Some((dot(p.mark().tone), p.line()))
}

/// The corner as of `now_ms`.
#[must_use]
pub fn of(e: &EngineState, now_ms: u64) -> Vitals {
    let (dot, state) = state(e, now_ms);
    let meters = meters(e);
    Vitals {
        dot,
        state,
        note: note(e, now_ms),
        meters,
        pull: pull(e, now_ms),
    }
}

/// `3 awake · 1 asleep · 1 stopped`: every container there is, in the Containers tab's words, so the status line,
/// the corner and the tab's head never disagree. Nothing when there is none.
#[must_use]
pub fn counts(e: &EngineState) -> String {
    let census = super::Census::of(e);
    if census.all == 0 {
        return String::new();
    }
    census.counts().join(" · ")
}

#[cfg(test)]
#[path = "vitals_tests.rs"]
mod tests;
