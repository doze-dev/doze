//! `containers/left-volumes.json` in the Doze home: which container, of which image, each unnamed volume that `rm` left
//! behind was made for. The engine forgets that with the container, and `clean --volumes` is where a person asks. Only
//! told, never acted on; one that is not in it is said not to be known.

use doze_containers_client::control::VolumeView;
use doze_containers_view::Container;
use doze_containers_view::left_volumes::{Origin, Origins};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    container: String,
    image: String,
}

fn path(home: &Path) -> PathBuf {
    home.join("containers").join("left-volumes.json")
}

fn entries(home: &Path) -> BTreeMap<String, Entry> {
    std::fs::read(path(home))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// What is known of the volumes left behind.
pub(crate) fn read(home: &Path) -> Origins {
    let origin = |e: Entry| Origin {
        container: e.container,
        image: e.image,
    };
    entries(home)
        .into_iter()
        .map(|(name, e)| (name, origin(e)))
        .collect()
}

/// Writes that `left` were `c`'s, and forgets those that are not among `all` any more. Whether it can be written changes
/// nothing of the removal.
pub(crate) fn note(home: &Path, c: &Container, left: &[&VolumeView], all: &[VolumeView]) {
    let mut known = entries(home);
    known.retain(|name, _| all.iter().any(|v| v.name == *name));
    for v in left {
        let e = Entry {
            container: c.name.clone(),
            image: c.image.clone(),
        };
        known.insert(v.name.clone(), e);
    }
    let at = path(home);
    let fresh = at.with_extension(format!("{}.tmp", std::process::id()));
    let written = serde_json::to_vec_pretty(&known)
        .map_err(std::io::Error::from)
        .and_then(|text| {
            if let Some(folder) = at.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::write(&fresh, text)?;
            std::fs::rename(&fresh, &at)
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
}
