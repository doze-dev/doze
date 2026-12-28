//! What the engine reports as it goes: a pull's steps and the events of `events`.

use doze_oci::Digest;
use serde::{Deserialize, Serialize};

use crate::common::StreamTicket;
use crate::control_meters::{DiskReclaimView, StatsView};
#[cfg(doc)]
use crate::control_views::WakeView;
use crate::control_views::{
    ContainerView, DiskView, EngineView, ImageView, NeedsYouView, VolumeView,
};

/// A step of a pull.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "step")]
pub enum PullProgress {
    /// The manifest is known.
    Resolved {
        /// Layers in the image.
        layers: u32,
        /// Bytes to fetch in all.
        bytes: u64,
        /// The image as it was asked for (`redis:8`), so a pull in flight can be named. Absent from an engine
        /// that does not say; the image is then named only once it is ready.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },
    /// A layer is being fetched, or converted.
    Layer {
        /// Its digest.
        digest: Digest,
        /// `cached`, `fetching`, `fetched`, `converting` or `done`.
        state: String,
        /// How many of its bytes are here. An engine up to doze-containers 0.1.12 says the layer's whole size as soon as it
        /// is `fetching`, and 0 when it is `cached` or `fetched`.
        #[serde(default)]
        done_bytes: u64,
        /// The image as it was asked for, as in `resolved`: on `events`, where every client sees every pull,
        /// it tells one pull's layers from another's. Absent from an engine that does not say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },
    /// The image is ready.
    Ready(ImageView),
}

/// Something that happened. Each has a number that only grows, so a client that reconnects can ask for what it missed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Its number.
    pub seq: u64,
    /// When: milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// What.
    #[serde(flatten)]
    pub kind: EventKind,
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "event")]
#[allow(clippy::large_enum_variant)]
// WHY: the engine view grew by its warm window; boxing it here would change what every reader of an `engine`
// event writes (the SDK's users among them), for an event that is folded once and not stored
pub enum EventKind {
    /// The engine's state changed.
    Engine(EngineView),
    /// A container was made, started, slept, woke, exited or changed health.
    Container(Box<ContainerView>),
    /// A container was removed.
    ContainerRemoved {
        /// Its id.
        id: String,
    },
    /// A command run with `container.exec` ended.
    ExecExited {
        /// The exec's stream ticket.
        stream: StreamTicket,
        /// Its exit code.
        exit_code: i32,
        /// The id of the container it ran in, when it was a use of it: absent for a check the engine runs itself,
        /// and from an engine that does not say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
    },
    /// A pull moved on.
    Pull(PullProgress),
    /// Something needs the person (a container keeps exiting, a port is taken, a pull or a wake failed), or no
    /// longer does. A line written before the notice had a kind (the fault's fields alone) still reads.
    NeedsYou(NeedsYouView),
    /// The VM, or a container from sleep, was woken (decision D20: the wait is said where it can be, as an event): why, how long the VM took
    /// to be ready, and where that time went.
    Wake {
        /// What asked for it: `published port 8080`, `docker: POST /containers/create`, `control: engine.wake`.
        cause: String,
        /// Milliseconds from the request to the agent being ready.
        took_ms: u64,
        /// The stages in order, each with its milliseconds.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        stages: Vec<(String, u64)>,
        /// The container that was woken from sleep; absent for a wake of the VM.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// Who asked, when the cause came over the control protocol (as [`WakeView::client`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<String>,
    },
    /// A sample of the running containers, on a `stats` stream only (never on `events`).
    Stats(StatsView),
    /// An image came, or changed: a pull, a build, a load, a tag or untag, a commit, or a container made or removed
    /// that uses it (its `used_by`). Sent on `events` only to a client that asked for `stock`.
    Image(ImageView),
    /// An image was removed.
    ImageRemoved {
        /// Its manifest digest.
        digest: Digest,
    },
    /// A volume came, or changed: made, measured, or mounted by a container made or removed. As [`Image`], only
    /// with `stock`. The engine's own volumes are never sent.
    ///
    /// [`Image`]: EventKind::Image
    Volume(VolumeView),
    /// A volume was removed.
    VolumeRemoved {
        /// Its name.
        name: String,
    },
    /// What the engine holds on disk, and what a clean-up would remove now, after any change to the
    /// images, the volumes, or which containers use them. As [`Image`], only with `stock`; sent when either
    /// moved, never on a timer (logs growing do not send it).
    ///
    /// [`Image`]: EventKind::Image
    Disk {
        /// The totals, as `disk.usage` answers them.
        disk: DiskView,
        /// What `disk.reclaim {volumes: true}` would remove, as its dry run answers: the images no container
        /// uses and the volumes no container mounts, item by item. Its `images` alone are what a clean-up without
        /// `volumes` removes.
        reclaimable: DiskReclaimView,
    },
    /// An event this client does not know (an engine newer than it): read and passed over.
    #[serde(other)]
    Unknown,
}

impl EventKind {
    /// Whether this is one of the stock's events (images, volumes, the disk), which `events` sends only to a
    /// client that asked for `stock`.
    #[must_use]
    pub fn is_stock(&self) -> bool {
        matches!(
            self,
            Self::Image(_)
                | Self::ImageRemoved { .. }
                | Self::Volume(_)
                | Self::VolumeRemoved { .. }
                | Self::Disk { .. }
        )
    }
}
