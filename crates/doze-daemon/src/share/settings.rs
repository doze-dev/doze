//! What a shared container is made with, as a project's doze.hcl resolved it. A stand-in until the one of doze-config,
//! which reads doze.hcl, is there; what is used of it is this.

use doze_config::model::{Container, Volume};
use doze_config::{Instance, Kind, Spec};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Settings {
    pub image: String,
    pub port: u16,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// Name to path.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub volumes: BTreeMap<String, String>,
}

/// Without the values of `environment`.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("image", &self.image)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl Settings {
    /// # Errors
    /// What is wrong with them, without a value.
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.image.is_empty() || self.image.chars().any(char::is_whitespace) {
            return Err(format!("{:?} is not an image", self.image));
        }
        Ok(())
    }

    /// The names of those that are not the same, never a value.
    pub(crate) fn differs(&self, other: &Settings) -> Vec<String> {
        let mut names = Vec::new();
        let mut unless = |same: bool, name: &str| {
            if !same {
                names.push(name.to_owned());
            }
        };
        unless(self.image == other.image, "image");
        unless(self.port == other.port, "port");
        unless(self.command == other.command, "command");
        unless(self.volumes == other.volumes, "volume");
        let all: BTreeSet<&String> = self
            .environment
            .keys()
            .chain(other.environment.keys())
            .collect();
        for k in all {
            unless(
                self.environment.get(k) == other.environment.get(k),
                &format!("environment.{k}"),
            );
        }
        names
    }

    /// The container called `name`, as doze.hcl would have it.
    ///
    /// # Errors
    /// There is no such container.
    pub(crate) fn instance(&self, name: &str) -> Result<Instance, String> {
        self.check()?;
        let volumes = self.volumes.iter().map(|(name, path)| Volume {
            name: name.clone(),
            path: path.clone(),
            read_only: false,
        });
        Ok(Instance {
            kind: Some(Kind::Container),
            ty: doze_config::container::CONTAINER_ENGINE.into(),
            name: name.to_owned(),
            port: self.port,
            enabled: true,
            spec: Spec::Container(Box::new(Container {
                image: self.image.clone(),
                port: self.port,
                env: self.environment.clone(),
                command: self.command.clone(),
                volumes: volumes.collect(),
                init: true,
                trust_doze_ca: true,
                ..Container::default()
            })),
            ..Instance::default()
        })
    }
}

/// Whether a shared container may be called `name`: it is a DNS label, the first of its address.
///
/// # Errors
/// What a name may be.
pub(crate) fn name(name: &str) -> Result<(), String> {
    let letters = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    let ok = (1..=63).contains(&name.len())
        && name.bytes().all(letters)
        && !name.starts_with('-')
        && !name.ends_with('-');
    ok.then_some(()).ok_or_else(|| {
        format!(
            "{name:?} cannot be the name of a shared container: a to z, 0 to 9 and - inside it, at most 63 of them"
        )
    })
}
