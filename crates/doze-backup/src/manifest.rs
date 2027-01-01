//! `manifest.json`, the last entry of a backup: what is in it. A file without one was cut short.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The name of the entry.
pub const NAME: &str = "manifest.json";
/// The shape written here. One that is higher is a newer doze's.
pub const FORMAT: u32 = 1;

/// What every format says.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Made {
    pub(crate) format: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub format: u32,
    /// The doze that wrote it.
    pub doze: String,
    /// The project's stack.
    pub project: String,
    /// A word for the folder it was taken in, which does not say which: two projects may have one name.
    pub folder: String,
    /// When, RFC 3339 in UTC.
    pub taken: String,
    /// The system it was taken on (`darwin/arm64`).
    pub platform: String,
    /// It is what a restore replaced, kept for the way back.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub before_restore: bool,
    /// That restore was an undo: the file whose data it put back. Its `blocks` are undone by it, and are not undone again.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub undid: String,
    pub blocks: Vec<Block>,
    /// What the project has and this file does not.
    pub left_out: Vec<LeftOut>,
}

/// One block of doze.hcl and its data.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Block {
    pub name: String,
    /// `container`, `module` or `app`.
    pub kind: String,
    /// The image that wrote what is in its volumes, which is not always the one doze.hcl had by then; empty: it is not known,
    /// or there is nothing in them.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// The digest that image had.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub digest: String,
    /// A module's type (`kafka`) and version.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub module: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// The shared container it is, and the projects that used it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub shared: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
    pub parts: Vec<Part>,
    /// The tasks that had run against this data, as the project recorded them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, Value>,
    /// What its volumes were first filled with, as doze noted it: hashes, no values.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub first_start: Value,
    /// Its first start was not finished when it was copied, and how that ended: what is in it is a part of a set-up.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unfinished: String,
}

/// A volume, or a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    /// The volume's name in doze.hcl; `data` for a folder.
    pub name: String,
    /// `volume` or `folder`.
    pub kind: String,
    /// Where a volume is mounted.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// The entry that holds it; `None`: there was nothing.
    pub file: Option<String>,
    /// Bytes of its files.
    pub bytes: u64,
    /// Bytes and SHA-256 of the entry.
    pub stored: u64,
    pub sha256: String,
}

/// What was not copied, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LeftOut {
    pub block: String,
    pub what: String,
    pub why: String,
}

impl Manifest {
    /// Why it says nothing that could be gone by: two things in it have one name.
    pub(crate) fn twice(&self) -> Option<String> {
        let (mut seen, mut files) = (BTreeSet::new(), BTreeSet::new());
        for b in &self.blocks {
            if !seen.insert((&b.name, None)) {
                return Some(format!("the block {} twice", b.name));
            }
            for p in &b.parts {
                if !seen.insert((&b.name, Some(&p.name))) {
                    return Some(format!("{} of {} twice", p.name, b.name));
                }
                if p.file.as_ref().is_some_and(|f| !files.insert(f)) {
                    return Some("one entry as two parts".into());
                }
            }
        }
        None
    }

    /// The word for the folder `at`.
    #[must_use]
    pub fn word_of(at: &std::path::Path) -> String {
        use sha2::Digest;
        let mut hash = hex::encode(sha2::Sha256::digest(at.to_string_lossy().as_bytes()));
        hash.truncate(12);
        hash
    }

    #[must_use]
    pub fn block(&self, name: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.name == name)
    }

    /// Bytes of all of its files.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.blocks.iter().map(Block::bytes).sum()
    }
}

impl Block {
    #[must_use]
    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.parts.iter().map(|p| p.bytes).sum()
    }
}
