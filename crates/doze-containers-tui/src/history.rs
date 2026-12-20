//! What the view has seen of each container since it was opened: its memory at each sample, and when it went from
//! awake to asleep to off. Kept here only: the engine is asked for nothing, and a new view starts empty.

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
    /// Each spell and when the view first saw it, oldest first.
    pub spells: VecDeque<(u64, Spell)>,
}

impl History {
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

/// Keeps a sample of each container's memory.
pub(crate) fn sampled(m: &mut Model, samples: &[ContainerStatsView]) {
    for s in samples {
        let kept = &mut m.history.entry(s.id.clone()).or_default().memory;
        kept.push_back(s.memory_bytes);
        if kept.len() > SAMPLES {
            kept.pop_front();
        }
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
        let spells = &mut m.history.entry(id).or_default().spells;
        if spells.back().is_none_or(|(_, last)| *last != spell) {
            spells.push_back((now, spell));
            if spells.len() > CHANGES {
                spells.pop_front();
            }
        }
    }
}
