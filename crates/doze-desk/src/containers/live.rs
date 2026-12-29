//! A container page's live charts: its memory, CPU and network over the last minute, from the
//! meters the engine samples while a window shows (`stats`), each with its figure now, its peak over the minute
//! and when each reading was taken, for the hover (`12% · 5s ago`). Nothing is read for them: the readings are
//! kept as the samples go by ([`History`], in [`super::EngineState`]). A container that sleeps or stops is absent
//! from the samples, so its charts are its last minute awake, said so; nothing here ever wakes it.
//!
//! The network is the engine's count of bytes in and out since the container started; the chart is its rate
//! between two readings, so it needs two.

use doze_containers_client::control::ContainerStatsView;
use doze_containers_view::container::is_awake;
use doze_containers_view::format::{bytes, span};

use super::state::EngineState;
use crate::page::parts::Chart;

/// How far back the charts go.
pub const SPAN_MS: u64 = 60_000;
/// The most readings kept for one container, whatever the sampling's pace.
const KEEP: usize = 64;

/// One sample of one container, when it was taken.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reading {
    /// When it was taken (milliseconds since the epoch).
    pub at_ms: u64,
    /// Its memory, bytes.
    pub memory: u64,
    /// Its CPU since the sample before, percent of one CPU; absent in its first sample.
    pub cpu: Option<f64>,
    /// Bytes received and sent since it started, when the engine counts them.
    pub net: Option<(u64, u64)>,
}

/// Each container's readings over the last minute it was sampled, oldest first, by its id.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    by: Vec<(String, Vec<Reading>)>,
}

impl History {
    /// Takes in the sample `s` taken at `at_ms`, dropping what is older than [`SPAN_MS`] before it (one reading
    /// further back is kept, for the network's rate at the minute's start).
    pub fn push(&mut self, s: &ContainerStatsView, at_ms: u64) {
        let r = Reading {
            at_ms,
            memory: s.memory_bytes,
            cpu: s.cpu_percent,
            net: s.net_rx_bytes.zip(s.net_tx_bytes),
        };
        let slot = match self.by.iter().position(|(id, _)| *id == s.id) {
            Some(i) => self.by.get_mut(i),
            None => {
                self.by.push((s.id.clone(), Vec::new()));
                self.by.last_mut()
            }
        };
        let Some((_, rs)) = slot else {
            return;
        };
        rs.retain(|x| x.at_ms < at_ms);
        rs.push(r);
        let from = at_ms.saturating_sub(SPAN_MS);
        while rs.len() > KEEP || rs.get(1).is_some_and(|x| x.at_ms <= from) {
            rs.remove(0);
        }
    }

    /// The readings of the container `id`, oldest first.
    #[must_use]
    pub fn of(&self, id: &str) -> &[Reading] {
        self.by
            .iter()
            .find(|(x, _)| x == id)
            .map_or(&[], |(_, rs)| rs.as_slice())
    }

    /// Forgets every container but those that `held` says are there.
    pub fn keep(&mut self, held: impl Fn(&str) -> bool) {
        self.by.retain(|(id, _)| held(id));
    }

    /// Forgets the container `id` (it was removed).
    pub fn forget(&mut self, id: &str) {
        self.by.retain(|(x, _)| x != id);
    }
}

/// A share of one CPU as the charts write it: `0.4%` under ten, `14%` above.
#[must_use]
pub fn percent(p: f64) -> String {
    let p = if p.is_finite() { p.max(0.) } else { 0. };
    if p < 10. {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

/// Bytes a second: `0 B/s`, `5.3 KB/s`.
#[must_use]
pub fn rate(v: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    // WHY: a non-negative rate, far under 2^64
    let b = if v.is_finite() {
        v.max(0.).round() as u64
    } else {
        0
    };
    format!("{}/s", bytes(b))
}

/// A reading's age at `now_ms`: `now`, `5s ago`, `2h ago`.
fn ago(now_ms: u64, at_ms: u64) -> String {
    let ms = now_ms.saturating_sub(at_ms);
    if ms < 1_000 {
        "now".to_owned()
    } else {
        format!("{} ago", span(ms))
    }
}

#[allow(clippy::cast_precision_loss)] // WHY: bytes on a chart; f64 holds 2^53 exactly
fn mb(b: u64) -> f64 {
    b as f64
}

/// One chart of `points` (each with when it was read), its figure the last, its peak the highest.
fn chart(points: &[(u64, f64)], label: fn(f64) -> String, extra: &str, s: &Said) -> Chart {
    let vs: Vec<f64> = points.iter().map(|(_, v)| *v).collect();
    let peak = vs.iter().copied().fold(0., f64::max);
    let (lo, hi) = doze_display::scale(&vs, 0., false);
    let mut sub = vec![format!("peak {}", label(peak))];
    if !extra.is_empty() {
        sub.push(extra.to_owned());
    }
    Chart {
        now: vs.last().map(|v| label(*v)).unwrap_or_default(),
        sub: sub.join(" · "),
        peak: label(peak),
        points: vs,
        lo,
        hi,
        span: s.span.clone(),
        ago: points.iter().map(|(at, _)| ago(s.now_ms, *at)).collect(),
        ..Chart::default()
    }
}

struct Said {
    now_ms: u64,
    span: String,
}

/// The charts of the container `name` as of `now_ms`: Memory, CPU and, when the engine counts it, Network, each
/// `(its key, its chart)`. Nothing before two readings: one point is not a line.
#[must_use]
pub fn charts(e: &EngineState, name: &str, now_ms: u64) -> Vec<(&'static str, Chart)> {
    let Some(c) = e.containers.iter().find(|c| c.name == name) else {
        return Vec::new();
    };
    let rs = e.history.of(&c.id);
    let from = rs.last().map_or(0, |r| r.at_ms.saturating_sub(SPAN_MS));
    let shown: Vec<&Reading> = rs.iter().filter(|r| r.at_ms >= from).collect();
    if shown.len() < 2 {
        return Vec::new();
    }
    let s = Said {
        now_ms,
        span: if is_awake(c) {
            "minute".to_owned()
        } else {
            "minute it was awake".to_owned()
        },
    };
    let memory: Vec<(u64, f64)> = shown.iter().map(|r| (r.at_ms, mb(r.memory))).collect();
    let cpu: Vec<(u64, f64)> = shown
        .iter()
        .map(|r| (r.at_ms, r.cpu.unwrap_or(0.)))
        .collect();
    let mut out = vec![
        ("Memory", chart(&memory, bytes_label, "", &s)),
        ("CPU", chart(&cpu, percent, "of one CPU", &s)),
    ];
    let net: Vec<(u64, f64)> = rs
        .windows(2)
        .filter_map(|w| {
            let (a, b) = (w.first()?, w.get(1)?);
            let ((ai, ao), (bi, bo)) = (a.net?, b.net?);
            let moved = bi.saturating_sub(ai) + bo.saturating_sub(ao);
            let secs = mb(b.at_ms.saturating_sub(a.at_ms).max(1)) / 1000.;
            (b.at_ms >= from).then(|| (b.at_ms, mb(moved) / secs))
        })
        .collect();
    if net.len() >= 2 {
        out.push(("Network", chart(&net, rate, "in and out", &s)));
    }
    out
}

fn bytes_label(v: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    // WHY: a non-negative byte count
    bytes(if v.is_finite() { v.max(0.) as u64 } else { 0 })
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
