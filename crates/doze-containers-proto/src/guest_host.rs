//! The guest protocol's types for what comes from the host's own file system: a directory the host shares
//! with the VM, and what the agent says about the shares it holds. They are part of [`crate::guest`] and are
//! named from there.

use serde::{Deserialize, Serialize};

/// A directory of the host that the VM can see, and where: the engine attached it to the VM as (part of) a
/// virtio-fs device, and tells the agent so. A bind mount whose source is at or under `host_path` is then
/// made from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareSpec {
    /// The directory on the host, absolute and with every symlink already resolved (the engine resolves:
    /// only the host can).
    pub host_path: String,
    /// The virtio-fs device's tag. The agent mounts each tag once.
    pub tag: String,
    /// The directory's name inside the device, for a device that shows several directories; absent when
    /// the device shows this one directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether the host shares it read-only. A plan that binds from it read-write is then refused.
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: the signature serde's `skip_serializing_if` calls
fn is_false(b: &bool) -> bool {
    !*b
}

/// A share the agent holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareListing {
    /// What it was added as.
    #[serde(flatten)]
    pub spec: ShareSpec,
    /// The containers the agent holds whose latest plan binds something from it.
    #[serde(default)]
    pub used_by: Vec<String>,
}

/// What a `file-events` request did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Raised {
    /// Names the guest's kernel was told are there (each raised a create, move or modify as it found them).
    #[serde(default)]
    pub files: u32,
    /// Names it was told are gone (each raised a delete, or the delete half of a move).
    #[serde(default)]
    pub directories: u32,
    /// Paths that raised nothing: in no share, the share itself, or not reached.
    #[serde(default)]
    pub skipped: u32,
}

/// A TCP port inside a container that leads to the engine (`engine-ports`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnginePort {
    /// The port, on `127.0.0.1` in the container's network namespace.
    pub port: u16,
    /// What each connection to it is announced as (`socket` of [`crate::guest::Event::SocketConnection`]):
    /// the engine's own name for the service behind it, never a path of the host.
    pub name: String,
}
