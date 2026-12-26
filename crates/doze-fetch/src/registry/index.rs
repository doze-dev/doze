//! A module's signed release index (`<ns>/<name>/index.yaml`, schema 1), as doze-registry's `scripts/publish.mjs`
//! writes it. Its seal ([`super::seal`]) is over the whole file, so a host cannot lie about any of it: the doze a
//! release needs, its protocol, its engines, what is stable. Its serial only grows, so an older index is known for one
//! ([`super::seen`]). Each artifact's own signature covers what doze would run.
//!
//! The file also has a `signature` over some of its fields. That is for the dozes from before the seal, and is not
//! read here.

use super::seal;
use super::serial;
use super::signed::Refused;
use super::yaml::{self, YamlError, entries, scalar, sub, text, texts};
use doze_order::Keyed;
use ed25519_dalek::VerifyingKey;
use std::collections::BTreeMap;
use yaml_rust2::Yaml;

/// The only schema this doze reads.
pub const SCHEMA: i64 = 1;

/// One downloadable archive of a release, for one platform.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Artifact {
    pub url: String,
    pub sha256: String,
    pub sig: String,
}

/// One published module version.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Release {
    /// The module protocol this build speaks.
    pub protocol: i64,
    /// The engine majors it runs; empty means no gate.
    pub engines: Vec<String>,
    pub artifacts: BTreeMap<String, Artifact>,
    /// The oldest doze that runs it; empty for older releases.
    pub doze: String,
}

/// A module's index.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Index {
    pub module: String,
    pub namespace: String,
    pub releases: BTreeMap<String, Release>,
    pub channels: BTreeMap<String, String>,
    /// Higher in each index than in the one it replaces: when it was made, as `YYYYMMDDhhmmss` in UTC. 0 for none.
    pub serial: i64,
}

/// Why a file is not an index to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    /// The registry did not seal it as it stands.
    Refused(Refused),
    /// Sealed, and not an index this doze can read.
    Unreadable(YamlError),
}

/// Reads an index as it was served or kept: its seal first, and then only what the seal is over.
pub fn open(file: &[u8], key: &VerifyingKey) -> Result<Index, Unusable> {
    let text = seal::open(file, key).map_err(Unusable::Refused)?;
    let idx = parse(&String::from_utf8_lossy(text)).map_err(Unusable::Unreadable)?;
    if serial::time(idx.serial).is_none() {
        return Err(Unusable::Unreadable(YamlError::new(
            "its serial is not the time it was signed",
        )));
    }
    Ok(idx)
}

// fuzz:parser fuzz_index
/// Reads an index, sealed or not. Anything but schema 1 is refused (the module must be re-published for this doze).
pub fn parse(text_: &str) -> Result<Index, YamlError> {
    let h = yaml::mapping(text_)?;
    if yaml::get(&h, "schema").as_i64() != Some(SCHEMA) {
        return Err(YamlError::new(format!(
            "not a schema-{SCHEMA} module index"
        )));
    }
    let module = text(&h, "module");
    if module.is_empty() {
        return Err(YamlError::new("the index names no module"));
    }
    let mut releases = BTreeMap::new();
    for (version, r) in sub(&h, "releases")?.into_iter().flat_map(entries) {
        releases.insert(version.clone(), release(&version, r)?);
    }
    let channels = sub(&h, "channels")?
        .into_iter()
        .flat_map(entries)
        .filter_map(|(k, v)| scalar(v).map(|v| (k, v)))
        .keyed();
    Ok(Index {
        module,
        namespace: text(&h, "namespace"),
        releases,
        channels,
        serial: yaml::get(&h, "serial").as_i64().unwrap_or_default(),
    })
}

fn release(version: &str, r: &Yaml) -> Result<Release, YamlError> {
    let Yaml::Hash(r) = r else {
        return Err(YamlError::new(format!(
            "release {version} is not a mapping"
        )));
    };
    let Some(protocol) = yaml::get(r, "protocol").as_i64() else {
        return Err(YamlError::new(format!(
            "release {version} has no protocol number"
        )));
    };
    let mut artifacts = BTreeMap::new();
    for (triple, a) in sub(r, "artifacts")?.into_iter().flat_map(entries) {
        let Yaml::Hash(a) = a else {
            return Err(YamlError::new(format!(
                "release {version}: artifact {triple} is not a mapping"
            )));
        };
        artifacts.insert(
            triple,
            Artifact {
                url: text(a, "url"),
                sha256: text(a, "sha256"),
                sig: text(a, "sig"),
            },
        );
    }
    Ok(Release {
        protocol,
        engines: texts(r, "engines"),
        artifacts,
        doze: text(r, "doze"),
    })
}

impl Index {
    /// The `stable` channel's head, if the index names one.
    pub fn stable(&self) -> Option<&str> {
        self.channels.get("stable").map(String::as_str)
    }
}
