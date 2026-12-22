//! What the view has seen of each container since it was opened: its memory, CPU, processes and network traffic at
//! each sample while it ran, and when it went from awake to asleep to off. Kept here only: the engine is asked for
//! nothing, and a new view starts empty.

use crate::model::Model;
use doze_containers_client::control::{ContainerPhase, ContainerStatsView};
use std::collections::VecDeque;

/// The samples and the changes kept of one container; the oldest goes first.
const SAMPLES: usize = 120;
const CHANGES: usize = 64;

/// What a container was doing over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spell {
    Awake,
    Asleep,
    Off,
}

impl Spell {
    fn of(phase: ContainerPhase) -> Spell {
        match phase {
            ContainerPhase::Asleep => Spell::Asleep,
            ContainerPhase::Exited | ContainerPhase::Created => Spell::Off,
            _ => Spell::Awake,
        }
    }
}

/// One container's.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    /// Its memory at each sample, in bytes.
    pub memory: VecDeque<u64>,
    /// Its CPU at each sample that said one, in percent of one CPU: a container's first sample says none.
    pub cpu: VecDeque<f64>,
    /// Its processes at each sample.
    pub pids: VecDeque<u32>,
    /// The bytes a second it received and sent between each sample and the one before it.
    pub net: VecDeque<(u64, u64)>,
    /// Its network counters as last sampled: when, received, sent. `None` for a container the engine counts no
    /// traffic for (it has no network of its own), and before the first sample.
    pub(crate) counted: Option<(u64, u64, u64)>,
    /// Each spell and when the view first saw it, oldest first.
    pub spells: VecDeque<(u64, Spell)>,
}

fn kept<T>(of: &mut VecDeque<T>, sample: T) {
    of.push_back(sample);
    if of.len() > SAMPLES {
        of.pop_front();
    }
}

impl History {
    /// Whether the engine counts this container's traffic: one with no network of its own has none to count.
    #[must_use]
    pub fn networked(&self) -> bool {
        self.counted.is_some()
    }

    /// Keeps the rate between the counters `at_ms` and the ones before them. Counters lower than the last ones are a
    /// new process's (it was restarted between two samples): its rates start again, and no rate is made of the two.
    fn flowed(&mut self, counters: Option<(u64, u64)>, at_ms: u64) {
        let Some((rx, tx)) = counters else {
            self.counted = None;
            self.net.clear();
            return;
        };
        match self.counted {
            Some((at, was_rx, was_tx)) if rx >= was_rx && tx >= was_tx => {
                let ms = u128::from(at_ms.saturating_sub(at));
                // Two samples of one moment say no rate; the earlier stays what the next is measured from.
                if ms == 0 {
                    return;
                }
                let a_second =
                    |bytes: u64| u64::try_from(u128::from(bytes) * 1000 / ms).unwrap_or(u64::MAX);
                kept(
                    &mut self.net,
                    (a_second(rx - was_rx), a_second(tx - was_tx)),
                );
            }
            Some(_) => self.net.clear(),
            None => {}
        }
        self.counted = Some((at_ms, rx, tx));
    }

    /// Forgets the samples: what ran has stopped, and what runs next is drawn from its own.
    fn rested(&mut self) {
        self.memory.clear();
        self.cpu.clear();
        self.pids.clear();
        self.net.clear();
        self.counted = None;
    }

    /// How long each spell lasted, the last one up to `now_ms`.
    #[must_use]
    pub fn lasted(&self, now_ms: u64) -> Vec<(Spell, u64)> {
        let ends = self
            .spells
            .iter()
            .skip(1)
            .map(|(at, _)| *at)
            .chain([now_ms]);
        self.spells
            .iter()
            .zip(ends)
            .map(|((from, spell), to)| (*spell, to.saturating_sub(*from)))
            .collect()
    }
}

/// Keeps a sample, taken at `at_ms`, of each container it measured.
pub(crate) fn sampled(m: &mut Model, samples: &[ContainerStatsView], at_ms: u64) {
    for s in samples {
        let h = m.history.entry(s.id.clone()).or_default();
        kept(&mut h.memory, s.memory_bytes);
        kept(&mut h.pids, s.pids);
        // A figure that is no number, or under nothing, is no sample.
        if let Some(cpu) = s.cpu_percent.filter(|p| p.is_finite() && *p >= 0.0) {
            kept(&mut h.cpu, cpu);
        }
        h.flowed(s.net_rx_bytes.zip(s.net_tx_bytes), at_ms);
    }
}

/// Notes what every container is doing now, where that has changed, and forgets the ones that have gone.
pub(crate) fn noted(m: &mut Model) {
    let now = m.now_ms;
    let seen: Vec<(String, Spell)> = m
        .containers
        .iter()
        .map(|c| (c.id.clone(), Spell::of(c.phase)))
        .collect();
    m.history.retain(|id, _| seen.iter().any(|(s, _)| s == id));
    for (id, spell) in seen {
        let h = m.history.entry(id).or_default();
        // A sample that comes after its container stopped is of nothing that runs.
        if spell != Spell::Awake {
            h.rested();
        }
        let spells = &mut h.spells;
        if spells.back().is_none_or(|(_, last)| *last != spell) {
            spells.push_back((now, spell));
            if spells.len() > CHANGES {
                spells.pop_front();
            }
        }
    }
}
