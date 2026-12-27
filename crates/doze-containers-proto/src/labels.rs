//! The labels both sides of the control protocol read, named once: doze's stack daemon writes them, the engine
//! acts on them, and the clients show what they mean. A rename here reaches every reader at its next SDK tag; a
//! literal copy elsewhere would build cleanly and break silently (a prune that no longer sees a stack's volume).

use std::collections::BTreeMap;

/// The doze stack a container or volume belongs to: doze's stack daemon puts it on each it makes. No clean-up
/// removes one; removing one by name still works.
pub const STACK: &str = "dev.doze.stack";
/// The block of the stack's `doze.hcl` a container was made from.
pub const BLOCK: &str = "dev.doze.block";
/// Where the container it was made for mounts an unnamed volume (`/var/lib/postgresql/data`): with [`STACK`] and
/// [`BLOCK`] it says whose data is in a volume whose container is gone.
pub const PATH: &str = "dev.doze.path";
/// The port the stack serves a container on (its block's `port`).
pub const PORT: &str = "dev.doze.port";
/// The container trusts doze's root certificate: the engine puts the root in it.
pub const CA: &str = "dev.doze.ca";
/// A container's sleep rule, in idle seconds (`docker run --label dev.doze.sleep=300`).
pub const SLEEP: &str = "dev.doze.sleep";
/// How a container is judged ready, as [`crate::control::ReadyProbe::parse`] reads it (`port`, `health`,
/// `exec:pg_isready -U app`, `http:/healthz`, `log:ready`): `docker run --label dev.doze.ready=health`. Without
/// it: one of its published TCP ports listening inside it. Its health check is a probe only when this says so.
pub const READY: &str = "dev.doze.ready";
/// How long a container is given to become ready after its process starts, as
/// [`crate::control::parse_ready_within`] reads it (`90s`, or milliseconds). Connections to its published ports
/// are held for at most this long. Without it the engine's own default applies.
pub const READY_WITHIN: &str = "dev.doze.ready-within";
/// Something the engine runs for itself (the builder of `docker build`, and its volume): never listed, never
/// removed by a client, never cleaned up.
pub const MANAGED: &str = "dev.doze.managed";

/// Docker Compose's label for a container's project.
pub const COMPOSE_PROJECT: &str = "com.docker.compose.project";
/// Docker Compose's label for a container's service.
pub const COMPOSE_SERVICE: &str = "com.docker.compose.service";
/// Docker Compose's label for a container's number within its service.
pub const COMPOSE_NUMBER: &str = "com.docker.compose.container-number";
/// Docker Compose's label for the directory the project was brought up in.
pub const COMPOSE_DIR: &str = "com.docker.compose.project.working_dir";
/// Docker Compose's label for the project's files.
pub const COMPOSE_FILES: &str = "com.docker.compose.project.config_files";

/// Whether these labels mark something the engine runs for itself ([`MANAGED`]).
#[must_use]
pub fn is_managed(labels: &BTreeMap<String, String>) -> bool {
    labels.contains_key(MANAGED)
}

/// Whether a doze stack owns the container or volume with these labels ([`STACK`]).
#[must_use]
pub fn stacks_own(labels: &BTreeMap<String, String>) -> bool {
    labels.contains_key(STACK)
}
