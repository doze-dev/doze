//! What a block's data is and where, for who copies it out and puts it back (`doze backup`, `doze restore`): the `data`
//! op's answer. Rust daemon, additive.

use super::share::ShareProject;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// One block.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataView {
    pub name: String,
    /// `container`, `module`, `app`, `task`; `shared` for a container that another daemon runs, which says the rest.
    pub kind: String,
    /// A container's image and the digest the one that is there was made from.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub digest: String,
    /// A module's type and version.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub module: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// The engine's name of its container; of a `shared` one, its name in the daemon that runs it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub container: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<DataVolume>,
    /// Its folder under doze's own (a module's, an app's `$DATA`), there or not; of a container, where doze's notes on its
    /// volumes are.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// What it uses that a backup has not, each with why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<DataLeftOut>,
    /// What is stopped while it is copied: it, and what uses it, of what is awake now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sleeps: Vec<String>,
    /// The tasks that work on it, each with the record of how it last ran; `null`: it did not.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, Value>,
    /// The projects that use a shared container.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<ShareProject>,
    /// Why it can be neither copied nor replaced now.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refused: String,
    /// A restore of it was cut short and is not undone, so what is there is neither the old data nor the new: why, and the
    /// ways on. It cannot be copied, and only be replaced by who gives the old up.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub half_restored: String,
    /// Its first start runs still: a copy would cut it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sets_up: bool,
    /// Its first start was not finished: how that ended. It is copied only by who names it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unfinished: String,
    /// Why it can be copied and not replaced.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub not_replaced: String,
}

/// A volume of a container.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataVolume {
    /// Its name in doze.hcl, and the engine's.
    pub name: String,
    pub volume: String,
    /// Where it is mounted.
    pub path: String,
    /// It is there now, with so many bytes.
    pub there: bool,
    pub bytes: u64,
    /// What the engine has it say of whose it is; of one that is not there, what one made for the block would.
    pub labels: BTreeMap<String, String>,
}

/// Something a backup has not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataLeftOut {
    pub what: String,
    pub why: String,
}
