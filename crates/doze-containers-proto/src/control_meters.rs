//! What `stats` pushes and what `disk.reclaim` answers: meters for `doze top`, and a clean-up said item by item.

use doze_oci::Digest;
use serde::{Deserialize, Serialize};

/// One sample of every running container, pushed by `stats` (the event `stats`). The event's `at_ms` is when it
/// was taken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatsView {
    /// Each running container the agent measured. A container asleep or stopped is absent.
    pub containers: Vec<ContainerStatsView>,
    /// The VM's physical memory footprint in bytes as this sample was taken (`EngineView::footprint_bytes`), so a
    /// client that shows it follows it from the samples alone. Absent from an engine that does not say.
    ///
    /// [`EngineView::footprint_bytes`]: crate::control::EngineView::footprint_bytes
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint_bytes: Option<u64>,
}

/// What one container uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContainerStatsView {
    /// Its id.
    pub id: String,
    /// Memory in bytes (the cgroup's `memory.current`).
    pub memory_bytes: u64,
    /// CPU time used since it started, in microseconds.
    pub cpu_usec: u64,
    /// CPU since the stream's previous sample, in percent of one CPU (two busy CPUs are 200). Absent in a
    /// container's first sample on the stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<f64>,
    /// Processes.
    pub pids: u32,
    /// Bytes it has received over its network interfaces since it started, all of them together. Absent for a
    /// container with no network of its own (`--network host` or `none`), and from an engine that does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_rx_bytes: Option<u64>,
    /// Bytes it has sent, as [`ContainerStatsView::net_rx_bytes`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_tx_bytes: Option<u64>,
}

/// What `disk.reclaim` removed, or with `dry_run` would remove, item by item: exactly what goes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DiskReclaimView {
    /// Nothing was removed: this is what would be.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// Images no container uses (stopped ones included), as `docker image prune -a` takes them.
    pub images: Vec<ImageGone>,
    /// Volumes no container mounts, only when asked (`volumes`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<VolumeGone>,
    /// Bytes given back on the host in all (layers, downloaded and converted, each counted once) and on the
    /// VM's data disk (volumes).
    pub bytes: u64,
}

/// An image that goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageGone {
    /// Its manifest digest.
    pub digest: Digest,
    /// The names that pointed at it; empty for a dangling image.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    /// The bytes that go with it: the layers no image that stays shares, each counted with the first image
    /// that held it.
    pub bytes: u64,
}

/// A volume that goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeGone {
    /// Its name.
    pub name: String,
    /// Its bytes as the agent last measured them; 0 when never measured.
    pub bytes: u64,
    /// When a container last mounted it (milliseconds since the Unix epoch): `last used 23 days ago`. Absent from
    /// an engine that does not keep it, and for a volume no container ever mounted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_ms: Option<u64>,
}
