//! Where a part of a block's data is on this machine.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    /// The block and the part, as the manifest names them.
    pub block: String,
    pub part: String,
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Folder(PathBuf),
    Volume {
        /// The engine's name of it.
        name: String,
        /// The container that mounts it, by the engine's name.
        container: String,
        /// What it says of whose it is, to be written on one made anew.
        labels: BTreeMap<String, String>,
    },
}

impl Place {
    /// `volume` or `folder`, as the manifest says it.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Place::Folder(_) => "folder",
            Place::Volume { .. } => "volume",
        }
    }
}
