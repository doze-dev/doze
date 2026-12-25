//! What sleeping is saving: the memory the sleepers held when they fell asleep, beside what the awake ones hold.

use crate::Container;
use crate::container::Memory;
use crate::format::{bytes, count};
use doze_containers_proto::control::ContainerStatsView;

/// The two figures and the words over them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saving {
    /// `141 MB`: what the sleepers held.
    pub figure: String,
    /// `given back by 3 sleeping containers`.
    pub words: String,
    /// What the awake ones hold now.
    pub awake: u64,
    /// What the sleepers held.
    pub asleep: u64,
}

/// What sleeping saves among `containers`, with their last samples; `None` when no sleeper is known to have held
/// anything.
#[must_use]
pub fn saving(containers: &[Container], stats: &[ContainerStatsView]) -> Option<Saving> {
    let (mut awake, mut asleep, mut sleepers) = (0_u64, 0_u64, 0_usize);
    for c in containers {
        let live = stats.iter().find(|s| s.id == c.id);
        match live.map_or_else(|| Memory::of(c), |s| Memory::Now(s.memory_bytes)) {
            Memory::Slept(held) => {
                asleep = asleep.saturating_add(held);
                sleepers += 1;
            }
            Memory::Now(holds) => awake = awake.saturating_add(holds),
            Memory::Unknown => {}
        }
    }
    (asleep > 0).then(|| Saving {
        figure: bytes(asleep),
        words: format!(
            "given back by {}",
            count(sleepers, "sleeping container", "sleeping containers")
        ),
        awake,
        asleep,
    })
}
