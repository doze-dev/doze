//! What an asleep instance held when it last ran: the desk's kept meters (`Series`, which a stack's daemon fills from
//! its own ring of readings when stats are first watched, up to the last two hours) for a stack's instance, the
//! engine's `last_memory_bytes` for a container outside stacks. Only a figure that was measured is given; nothing is
//! guessed, and a sum is given only when every part of it is known.

use doze_containers_client::control::ContainerPhase;
use doze_containers_view::Container;
use doze_display::{self as words, Kind, Look};

use crate::view::StackView;

/// The last reading above nothing of `inst` in `st`'s kept meters.
#[must_use]
pub fn last_run(st: &StackView, inst: &str) -> Option<u64> {
    let ram = st.series.get(inst)?.ram.iter().rev().find(|r| **r > 0.0)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    // WHY: a reading of bytes, kept as f64 for the charts; positive and well under 2^53
    Some(*ram as u64)
}

/// The asleep services of a running stack (tasks aside), by name.
#[must_use]
pub fn asleep(st: &StackView) -> Vec<(String, Kind)> {
    if !st.running {
        return Vec::new();
    }
    st.words()
        .instances
        .iter()
        .filter(|i| i.counts() && words::look(i) == Look::Asleep)
        .map(|i| (i.name.clone(), i.kind))
        .collect()
}

/// What the asleep ones hold when awake, added up; `None` unless each was measured.
#[must_use]
pub fn when_awake(st: &StackView) -> Option<u64> {
    let names = asleep(st);
    if names.is_empty() {
        return None;
    }
    names
        .iter()
        .map(|(n, _)| last_run(st, n))
        .sum::<Option<u64>>()
}

/// The asleep containers outside every stack (a stack's are its instances).
#[must_use]
pub fn asleep_outside(cs: &[Container]) -> Vec<&Container> {
    cs.iter()
        .filter(|c| doze_containers_view::home::outside(c) && c.phase == ContainerPhase::Asleep)
        .collect()
}
