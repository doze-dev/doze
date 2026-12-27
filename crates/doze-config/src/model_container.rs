//! A `container` block as the loaded stack has it (beside `model.rs`, which re-exports it).

use crate::model::{Probe, SharedContainer, Sleep};
use doze_module_proto::msg::instance::Transport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// The image the containers engine runs for a `container` block.
///
/// It is kept as JSON in the record of the shared containers: a field added later reads as its default there.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Container {
    /// A reference or a digest, as written.
    pub image: String,
    /// Its own port, the one the image listens on (`port`); 0: none. Doze fronts it at the instance's port.
    pub port: u16,
    pub env: BTreeMap<String, String>,
    /// Absolute, empty if none.
    pub env_file: String,
    /// Replaces the image's `CMD`; `None`: the image's.
    pub command: Option<Vec<String>>,
    /// Replaces the image's `ENTRYPOINT`; `None`: the image's.
    pub entrypoint: Option<Vec<String>>,
    /// `exec(…)` runs inside the container; `tcp()` and `http(…)` go to its port.
    pub ready: Option<Probe>,
    /// `None`: the containers engine's own default.
    pub ready_timeout: Option<Duration>,
    /// How long it gets to stop once it is asked; `None`: what its image says, else the engine's ten seconds.
    pub stop_timeout: Option<Duration>,
    pub sleep: Sleep,
    pub volumes: Vec<Volume>,
    pub mounts: Vec<Mount>,
    /// The mounts it starts without, as nothing sets the variable their folder comes from ([`crate::unset`]).
    #[serde(skip)]
    pub unset_mounts: Vec<UnsetMount>,
    /// `linux/amd64`, `linux/arm64`; empty: this machine's.
    pub platform: String,
    pub user: String,
    pub workdir: String,
    /// The doze root in its store and the variables clients read (on unless the block says `false`).
    pub trust_doze_ca: bool,
    /// The engine's init as its first process (on unless the block says `false`).
    pub init: bool,
    /// The block gives `host_port`: with names on, doze also holds 127.0.0.1 at that port for it (else it is reached
    /// by its name only, so no stack's start order decides who has a 127.0.0.1 port; docs/containers/addresses.md).
    pub host_port: bool,
}

/// `port "<name>" { port = … }`: one of a container's ports beside its main one. It is known with the block's name, as
/// references read it.
///
/// It is among the settings of a shared container, and kept in their record as JSON: a field added later reads as its
/// default there.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContainerPort {
    pub name: String,
    /// Where clients reach it: its `host_port`, else its `port`.
    pub port: u16,
    /// The one the image listens on.
    pub inside: u16,
    /// A `host_port` fixes it.
    pub host_port: bool,
    #[serde(
        with = "crate::shared_settings::carried",
        skip_serializing_if = "crate::container_ports::tcp"
    )]
    pub protocol: Transport,
    /// Its `url` template ([`crate::url`]); empty: none.
    #[serde(skip)]
    pub url: String,
}

/// `volume "<name>" { path = … }`: a volume of the engine's, kept by `doze down`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Volume {
    pub name: String,
    /// Where it is in the container.
    pub path: String,
    pub read_only: bool,
}

/// `mount { source = …, path = … }`: a folder of the project in the container.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mount {
    /// Absolute: relative to the file the block is in.
    pub source: String,
    /// Where it is in the container.
    pub path: String,
    pub read_only: bool,
    /// A folder, made when it is not there. Without it the block does not start.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub create: bool,
}

/// A mount whose folder comes from a variable nothing sets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UnsetMount {
    pub variable: String,
    /// Where it would be in the container.
    pub path: String,
}

/// A `container` block's name and ports, known before any block is decoded (its references need them).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContainerDecl {
    pub name: String,
    /// The port doze fronts it on, on this machine: `host_port`, else `port`; 0: none.
    pub port: u16,
    /// A `host_port` fixes it.
    pub host_port: bool,
    /// Its own port, inside the container (`port`); 0: none.
    pub inside: u16,
    /// What `port` carries (`protocol`): a UDP port has no `url` unless the block writes one.
    pub protocol: Transport,
    /// The block's `url` template ([`crate::url`]); empty: none.
    pub url: String,
    /// Projects share it (`shared = true`): its name and settings, once they are read.
    pub shared: Option<Box<SharedContainer>>,
    /// Where a shared one is reached: what the daemon that runs it said, or where doze.hcl puts it.
    pub address: String,
    /// Its ports beside the main one, in the file's order.
    pub ports: Vec<ContainerPort>,
    /// Where each of those of a shared one is reached, by its name.
    pub port_addresses: BTreeMap<String, String>,
}
