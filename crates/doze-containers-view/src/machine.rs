//! The engine as the app says it: its one line on Home's Machine line and in the menu bar (storyboard app-01 to
//! app-04, app-14), every in-between of a wake, a sleep and a failure (moves-03, 06, 07, 08), and the Engine
//! page's cards (app-09). The rule for waits: under a second only the mark and one word change; past a second
//! the line says what is being waited for.

use crate::Line;
use crate::engine;
use crate::format::{bytes, clock, count, seconds, span};
use crate::invocation::{Invocation, Os};
use crate::text::Mark;
use crate::wake;
use doze_containers_proto::control::{DiskView, EngineView, VmPhase};

/// What the line is about, before its state: `containers engine awake 41m · …`.
pub const SUBJECT: &str = "containers engine";
/// A wait this long gets words.
pub const WORDS_AFTER_MS: u64 = 1000;

/// What the app knows beside the engine's view.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    /// Now, in milliseconds since the epoch.
    pub now_ms: u64,
    /// How long the engine has been waking, as the app saw it begin.
    pub waking_for_ms: Option<u64>,
    /// The system.
    pub os: Os,
}

/// The engine's mark and what is said after [`SUBJECT`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// The mark.
    pub mark: Mark,
    /// `awake 41m · 1.1 GB · sleeps when idle`, `asleep · 7.9 MB`, `waking · boot`, `could not wake · at boot`.
    pub text: String,
}

/// `asleep 5h · 7.9 MB · wakes in about 0.4 s`; one that slept before its window ran out says why in place of its
/// figures (`asleep 2m · the Mac was short of memory`, moves-06).
fn asleep(v: &EngineView, seen: &Seen) -> String {
    let now_ms = seen.now_ms;
    let mut s = engine::state_word(v.vm).to_owned();
    if let Some(since) = v.since_ms {
        s.push_str(&format!(" {}", span(now_ms.saturating_sub(since))));
    }
    if let Some(why) = crate::who::slept_because(v, &Invocation::DOZE, seen.os) {
        s.push_str(&format!(" · {why}"));
        return s;
    }
    if let Some(b) = v.daemon_bytes {
        s.push_str(&format!(" · {}", bytes(b)));
    }
    if let (Some(_), Some(ms)) = (v.since_ms, v.wakes_in_ms) {
        s.push_str(&format!(" · wakes in about {}", seconds(ms)));
    }
    s
}

fn waking(v: &EngineView, seen: &Seen) -> String {
    let slow = seen.waking_for_ms.is_some_and(|ms| ms >= WORDS_AFTER_MS);
    match (slow, v.wakes_in_ms, &v.step) {
        (true, Some(ms), _) => format!(
            "waking, usually {} on {}",
            seconds(ms),
            seen.os.this_machine()
        ),
        (_, _, Some(step)) => format!("waking · {step}"),
        _ => "waking".to_owned(),
    }
}

fn awake(v: &EngineView, now_ms: u64) -> String {
    if let Some(w) = v.last_wake.as_ref().filter(|w| wake::fresh(w, now_ms)) {
        return format!("awake · woke in {}", crate::format::took(w.took_ms));
    }
    if v.running == 0 {
        return match v.sleeps_at_ms {
            Some(at) => format!(
                "awake · empty · sleeps in {}",
                clock(at.saturating_sub(now_ms))
            ),
            None => "awake · empty".to_owned(),
        };
    }
    let mut s = "awake".to_owned();
    if let Some(since) = v.since_ms {
        s.push_str(&format!(" {}", span(now_ms.saturating_sub(since))));
    }
    if v.footprint_bytes > 0 {
        s.push_str(&format!(" · {}", bytes(v.footprint_bytes)));
    }
    s.push_str(" · ");
    s.push_str(idle_word(v.warm_secs));
    s
}

/// What becomes of a running engine: with a window it `sleeps when idle`; without one it is `kept warm`.
#[must_use]
pub fn idle_word(warm_secs: Option<u64>) -> &'static str {
    match warm_secs {
        Some(_) => "sleeps when idle",
        None => "kept warm",
    }
}

/// The engine's line.
#[must_use]
pub fn line(v: &EngineView, seen: &Seen) -> Said {
    let (glyph, tone) = engine::glyph(v.vm);
    let text = match v.vm {
        VmPhase::Asleep => asleep(v, seen),
        VmPhase::Waking => waking(v, seen),
        VmPhase::Awake => awake(v, seen.now_ms),
        VmPhase::Stopping if v.running > 0 => format!(
            "stopping · {}",
            count(v.running as usize, "container", "containers")
        ),
        VmPhase::Stopping => "stopping".to_owned(),
        VmPhase::Failed => match &v.step {
            Some(step) => format!("could not wake · at {step}"),
            None => "could not wake".to_owned(),
        },
    };
    Said {
        mark: Mark { glyph, tone },
        text,
    }
}

/// The pill beside the Engine page's title: `awake 41m`, `asleep 5h`, `waking`.
#[must_use]
pub fn pill(v: &EngineView, now_ms: u64) -> Said {
    let (glyph, tone) = engine::glyph(v.vm);
    let word = match v.vm {
        VmPhase::Failed => "could not wake",
        other => engine::state_word(other),
    };
    let since = v
        .since_ms
        .filter(|_| matches!(v.vm, VmPhase::Awake | VmPhase::Asleep));
    Said {
        mark: Mark { glyph, tone },
        text: match since {
            Some(t) => format!("{word} {}", span(now_ms.saturating_sub(t))),
            None => word.to_owned(),
        },
    }
}

/// The engine's line in the menu bar: `Engine awake · 1.1 GB`, `Engine asleep · 7.9 MB`, `Engine waking`.
#[must_use]
pub fn menu_line(v: &EngineView) -> String {
    let word = match v.vm {
        VmPhase::Failed => "could not wake",
        other => engine::state_word(other),
    };
    let held = match v.vm {
        VmPhase::Awake if v.footprint_bytes > 0 => Some(v.footprint_bytes),
        VmPhase::Asleep => v.daemon_bytes,
        _ => None,
    };
    match held {
        Some(b) => format!("Engine {word} · {}", bytes(b)),
        None => format!("Engine {word}"),
    }
}

/// The Engine page's Memory card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    /// What the engine holds now: the VM's footprint while awake, the daemon's own while asleep. `-` unknown.
    pub now: String,
    /// `while 4 containers run`, `warm, with nothing running`, `asleep`.
    pub while_what: String,
    /// What it holds warm with nothing running, as last measured.
    pub warm: Option<String>,
    /// What it costs asleep.
    pub asleep: Option<String>,
}

/// The Memory card of `v`.
#[must_use]
pub fn memory(v: &EngineView) -> Memory {
    let awake = v.vm == VmPhase::Awake && v.footprint_bytes > 0;
    Memory {
        now: if awake {
            bytes(v.footprint_bytes)
        } else {
            v.daemon_bytes.map_or_else(|| "-".to_owned(), bytes)
        },
        while_what: match (v.vm, v.running) {
            (VmPhase::Awake, 0) => "warm, with nothing running".to_owned(),
            (VmPhase::Awake, n) => format!(
                "while {} {}",
                n,
                if n == 1 {
                    "container runs"
                } else {
                    "containers run"
                }
            ),
            (other, _) => engine::state_word(other).to_owned(),
        },
        warm: v.warm_bytes.map(bytes),
        asleep: v.daemon_bytes.map(bytes),
    }
}

/// Whether a surface can change the warm window here: it draws the choices only when it is
/// [`WarmControl::Settable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WarmControl {
    /// The window in force is said; nothing changes it.
    #[default]
    ReadOnly,
    /// The engine takes a new window: the choices are drawn.
    Settable,
}

/// A warm window a person can choose, in seconds; `None` is "Always".
pub const WARM_CHOICES: [(&str, Option<u64>); 5] = [
    ("Off", Some(0)),
    ("5 min", Some(300)),
    ("30 min", Some(1800)),
    ("1 hour", Some(3600)),
    ("Always", None),
];

/// The Engine page's Staying warm card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warm {
    /// What staying warm is for, with this machine's wake when it has been measured.
    pub sentence: String,
    /// The window in force: `30 min`, `Off`; nothing when the engine does not say.
    pub window: Option<String>,
    /// What the window costs: `30 min costs 140 MB for up to 30 min.`; nothing without both figures.
    pub cost: Option<String>,
    /// Whether the choices are drawn.
    pub control: WarmControl,
    /// The choices, each with whether it is the one in force. Empty when [`WarmControl::ReadOnly`].
    pub choices: Vec<(&'static str, bool)>,
}

/// A warm window in words; `None` is the engine's "never sleeps by itself".
#[must_use]
pub fn warm_word(secs: Option<u64>) -> String {
    secs.map_or_else(|| "Always".to_owned(), window_word)
}

/// The choice next to `now`, longer or shorter; `None` at that end. A window of the person's own (10 min) steps to the
/// choice beside it.
#[must_use]
pub fn warm_step(now: Option<u64>, longer: bool) -> Option<Option<u64>> {
    // `None`, always, is longer than any.
    let length = |secs: Option<u64>| secs.map_or(u128::MAX, u128::from);
    let mut choices = WARM_CHOICES.iter().map(|(_, secs)| *secs);
    if longer {
        choices.find(|s| length(*s) > length(now))
    } else {
        choices.rev().find(|s| length(*s) < length(now))
    }
}

/// The engine screen's lines: the choices with the one in force marked, then what the window means.
#[must_use]
pub fn warm_rows(now: Option<u64>) -> Vec<Line> {
    let mut row = Line::new();
    for (n, (word, secs)) in WARM_CHOICES.iter().enumerate() {
        let gap = if n == 0 { "" } else { " " };
        let word = word.to_lowercase();
        row = if *secs == now {
            row.text(gap).bright(format!("[{word}]"))
        } else {
            row.text(format!("{gap} {word} "))
        };
    }
    if WARM_CHOICES.iter().all(|(_, secs)| *secs != now) {
        row = row.text("   ").bright(format!("[{}]", warm_word(now)));
    }
    let notes: &[&str] = match now {
        None => &[WARM_NEVER],
        Some(0) => &["It sleeps as soon as its last container stops."],
        Some(_) => &[
            "It stays up this long after its last container stops.",
            WARM_SOONER,
        ],
    };
    let mut rows = vec![row];
    rows.extend(notes.iter().map(|n| Line::of(*n)));
    rows
}

/// A warm window as a person types it: `5m`, `1h`, `90s`, `off`, `always`.
#[must_use]
pub fn warm_typed(text: &str) -> Option<Option<u64>> {
    match text {
        "always" => return Some(None),
        "off" | "0" => return Some(Some(0)),
        _ => {}
    }
    let (number, unit) = text.split_at(text.len().checked_sub(1)?);
    let each = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return None,
    };
    if number.starts_with('+') {
        return None;
    }
    number.parse::<u64>().ok()?.checked_mul(each).map(Some)
}

/// When a VM with a window goes to sleep before it is over.
pub const WARM_SOONER: &str = "It sleeps sooner if memory is short or heavy work left it large.";

/// What "always" means.
pub const WARM_NEVER: &str = "The VM never sleeps by itself, however short memory gets.";

fn window_word(secs: u64) -> String {
    match secs {
        0 => "Off".to_owned(),
        s if s % 3600 == 0 => count((s / 3600) as usize, "hour", "hours"),
        s if s % 60 == 0 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

/// The Staying warm card of `v`.
#[must_use]
pub fn warm(v: &EngineView, control: WarmControl) -> Warm {
    let wake = v
        .wakes_in_ms
        .map(|ms| format!(" instead of waiting {} for a wake", seconds(ms)))
        .unwrap_or_default();
    Warm {
        sentence: format!(
            "After the last container stops, the engine stays warm so the next one starts at once{wake}."
        ),
        window: Some(warm_word(v.warm_secs)),
        cost: match (v.warm_secs, v.warm_bytes) {
            (Some(secs), Some(b)) if secs > 0 => Some(format!(
                "{w} costs {} for up to {w}. {WARM_SOONER}",
                bytes(b),
                w = window_word(secs)
            )),
            (None, _) => Some(WARM_NEVER.to_owned()),
            _ => None,
        },
        control,
        choices: match control {
            WarmControl::ReadOnly => Vec::new(),
            WarmControl::Settable => WARM_CHOICES
                .iter()
                .map(|(word, secs)| (*word, *secs == v.warm_secs))
                .collect(),
        },
    }
}

/// One part of the Engine page's Disk card.
#[derive(Debug, Clone, PartialEq)]
pub struct DiskPart {
    /// `Images`, `Volumes`, `Everything else`.
    pub name: &'static str,
    /// `9.8 GB`.
    pub size: String,
    /// Its share of everything the engine holds, 0 to 1: the bar.
    pub share: f64,
}

/// The Disk card's parts: images, volumes, and the rest (containers' own writes, the build cache, logs).
#[must_use]
pub fn disk(d: &DiskView) -> Vec<DiskPart> {
    let rest = d.containers_bytes + d.build_cache_bytes + d.logs_bytes;
    let total = crate::disk::total(d);
    [
        ("Images", d.images_bytes),
        ("Volumes", d.volumes_bytes),
        ("Everything else", rest),
    ]
    .into_iter()
    .map(|(name, b)| DiskPart {
        name,
        size: bytes(b),
        #[allow(clippy::cast_precision_loss)] // WHY: a share for a bar a few hundred pixels wide
        share: if total == 0 {
            0.0
        } else {
            b as f64 / total as f64
        },
    })
    .collect()
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
