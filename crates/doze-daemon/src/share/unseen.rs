//! What a shared container would lose sight of with other settings, as the wire has it. The containers engine says it
//! (`crate::container`); where it does not, or has no such container, the record's settings do, by the volumes that they
//! name.

use super::kept::Kept;
use crate::container::{ContainerPlanner, volume_of};
use doze_config::{SharedSettings, Unseen};
use doze_control::UnseenVolume;

/// The volumes of the container `name`, which `is` what it was made with, that one of the `asked` settings would not have.
/// `container` is that one. Blocks, for a moment.
pub(super) fn of(
    container: Option<&ContainerPlanner>,
    name: &str,
    is: &Kept,
    asked: &SharedSettings,
) -> Vec<UnseenVolume> {
    let said = container.and_then(|c| c.unseen().ok().flatten());
    let all = said.map(|s| s.unseen).unwrap_or_else(|| {
        let not_named = is.remains().volumes_not_in(asked);
        let named = |(volume, path): (String, String)| Unseen {
            volume: volume_of(doze_projects::shared::NAME, name, &volume),
            name: volume,
            path,
        };
        not_named.into_iter().map(named).collect()
    });
    all.into_iter().map(on_the_wire).collect()
}

fn on_the_wire(v: Unseen) -> UnseenVolume {
    UnseenVolume {
        volume: v.volume,
        name: v.name,
        path: v.path,
    }
}

/// The same, for the words that doze-config has.
pub(crate) fn in_words(all: &[UnseenVolume]) -> Vec<Unseen> {
    let of = |v: &UnseenVolume| Unseen {
        volume: v.volume.clone(),
        name: v.name.clone(),
        path: v.path.clone(),
    };
    all.iter().map(of).collect()
}
