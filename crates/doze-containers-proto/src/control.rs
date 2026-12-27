//! The control protocol: what the CLI, the app, doze-cloud and the Docker shim ask of the engine.

use std::collections::BTreeMap;

pub use doze_oci::Platform;
use doze_runspec::ContainerRequest;
use serde::{Deserialize, Serialize};

use crate::common::{Fault, StreamTicket};
pub use crate::control_events::{Event, EventKind, PullProgress};
pub use crate::control_hello::{Greeting, Hello};
pub use crate::control_meters::{
    ContainerStatsView, DiskReclaimView, ImageGone, StatsView, VolumeGone,
};
pub use crate::control_owner::Owner;
pub use crate::control_ready::{
    READY_WITHIN_MOST_MS, ReadyAsk, ReadyProbe, ReadyState, ReadyView, parse_ready_within,
};
pub use crate::control_settings::{Configure, Overlap, Proxy, ProxyMode, SettingsView};
pub use crate::control_views::{
    ContainerPhase, ContainerView, DiskView, EngineView, ImageView, NameView, NeedsYouView,
    ReclaimView, VmPhase, VolumeView, WakeView,
};
pub use crate::files::{DirEntry, DirListing, EntryKind, FileChunk, sort_entries};

/// A request: `{"id":7,"op":"container.start","container":"web"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Chosen by the client; unique among its requests in flight on this connection.
    pub id: u64,
    /// What is asked.
    #[serde(flatten)]
    pub op: Op,
}

/// Everything a client can ask. Each variant's doc says what comes back and whether asking wakes the VM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum Op {
    /// Ends the stream this client started with request `target`. Answers nothing of its own.
    #[serde(rename = "cancel")]
    Cancel {
        /// The id of the stream's request.
        target: u64,
    },
    /// The engine's state. Answers [`EngineView`]. Never wakes anything.
    #[serde(rename = "engine.status")]
    EngineStatus,
    /// Starts the VM now (the Containers page was opened, `doze up` began). Answers [`EngineView`] once it is up.
    #[serde(rename = "engine.wake")]
    EngineWake,
    /// Stops the VM: `doze containers sleep`, and with `exit` `doze containers stop`. Refused with `conflict`,
    /// naming them, while containers run, unless `force`: then every container is stopped first (marked stopped
    /// by the user, so restart policies leave them). Answers [`EngineView`]. With `exit` the daemon then exits
    /// (after the answer), as it would idle; the next connection starts it again.
    #[serde(rename = "engine.stop")]
    EngineStop {
        /// Stop running containers rather than refuse.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
        /// Let the daemon exit once the VM is stopped.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        exit: bool,
    },
    /// Sets the warm window, and keeps it across restarts of the engine: how long the VM stays up after its
    /// last container stops. Takes effect at once (a VM idle longer than the new window goes to sleep now).
    /// Answers [`EngineView`], whose `warm_secs` is the new window. Never wakes anything. An engine without it
    /// refuses the request as one it does not know.
    #[serde(rename = "engine.warm")]
    EngineWarm {
        /// Seconds; 0 sleeps at once. Absent: the VM never sleeps by itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secs: Option<u64>,
    },
    /// Every setting a person changes, as kept and as in force. Answers [`SettingsView`]. Never wakes anything.
    /// An engine without it refuses the request as one it does not know (`invalid`).
    #[serde(rename = "engine.settings")]
    EngineSettings,
    /// Changes settings and keeps them across restarts of the engine: only the fields that are there. Refused
    /// whole with `invalid`, saying which and why, when one cannot be (a ceiling over the machine's memory, a range
    /// that is not private). Answers the new [`SettingsView`]. Never wakes anything, and stops nothing: a new size
    /// waits for the VM's next start.
    #[serde(rename = "engine.configure")]
    EngineConfigure(Box<Configure>),
    /// What each running container uses, pushed: [`EventKind::Stats`] every `interval_ms` while the VM is awake,
    /// nothing while it sleeps. Never wakes anything, and is not a use: it keeps neither the VM nor the daemon
    /// up (a daemon that exits idle ends the stream with its connection).
    #[serde(rename = "stats")]
    Stats {
        /// Milliseconds between samples; absent is 1000, and less than 250 is 250.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interval_ms: Option<u32>,
    },
    /// A stream of everything that happens: [`Event`] frames until cancelled. Never wakes anything.
    #[serde(rename = "events")]
    Events {
        /// Replay from this event number first (0: everything still held); absent: only what happens from now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<u64>,
        /// Send the stock's events too ([`EventKind::is_stock`]: images, volumes, the disk). Absent: not, so a
        /// client that does not know them is never sent them. An engine that does not know the field sends none.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stock: bool,
    },
    /// Pulls an image. A stream of [`PullProgress`], ending with the image. Does not wake the VM: pulling and
    /// converting happen on the host.
    #[serde(rename = "image.pull")]
    ImagePull {
        /// The reference, as a person types it.
        reference: String,
        /// The platform; absent is the engine's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        platform: Option<Platform>,
    },
    /// Every image, each with the containers that use it. Answers a list of [`ImageView`]. Never wakes anything.
    #[serde(rename = "image.list")]
    ImageList,
    /// Removes an image nothing uses. Answers nothing.
    #[serde(rename = "image.remove")]
    ImageRemove {
        /// A reference or a digest.
        image: String,
    },
    /// Makes a container without starting it. Answers [`ContainerView`]. Does not wake the VM.
    #[serde(rename = "container.create")]
    ContainerCreate(Box<Create>),
    /// Starts a container (waking the VM if need be). Answers [`ContainerView`] once its process is running.
    #[serde(rename = "container.start")]
    ContainerStart {
        /// A name or an id.
        container: String,
    },
    /// Asks a container to stop, and kills it after the grace. Answers [`ContainerView`] once it has exited.
    #[serde(rename = "container.stop")]
    ContainerStop {
        /// A name or an id.
        container: String,
        /// Seconds of grace; absent is the container's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grace_secs: Option<u32>,
    },
    /// Puts a running container to sleep now, as its sleep rule would once it was idle: its process is asked to end
    /// as a stop asks it (its own signal and time, then SIGKILL), it reads `asleep` (`running` to Docker clients),
    /// its published ports stay open, and the next use wakes it (a connection to one, `start`, `exec`, `attach`).
    /// For a client that decides on its own when a container sleeps (doze's stack daemon, whose containers are made
    /// with [`Sleep::Never`]). Answers [`ContainerView`] once its process has ended. `unchanged` if it is asleep
    /// already, `conflict` if it does not run. Added to protocol 1: an older engine refuses it as an op it does not
    /// know (`invalid`).
    #[serde(rename = "container.sleep")]
    ContainerSleep {
        /// A name or an id.
        container: String,
        /// Only if nothing uses it, by the rule the engine's own sleep goes by: refused with `in-use` while a
        /// connection to it is carried, a command somebody ran in it runs, somebody who can type is attached to it, or
        /// it still sets itself up. For a client that asks because it has been idle; without it the container is put
        /// to sleep whatever uses it, as a person who asks wants. Added to protocol 1: an older engine passes over it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        if_unused: bool,
    },
    /// Waits until a running container's readiness is settled: its probe passed, or did not within its bound.
    /// Answers [`ContainerView`], whose `ready` says which and why; at once when it is settled already. Nothing is
    /// started or woken by it: `conflict` if the container does not run, or stops running while waited for (it
    /// exited or was put to sleep). The wait is the engine's own (it probes while the container starts, whoever
    /// asks); a client that waits here needs no probe and no timer of its own. Added to protocol 1: an older
    /// engine refuses it as an op it does not know (`invalid`).
    #[serde(rename = "container.ready")]
    ContainerReady {
        /// A name or an id.
        container: String,
        /// How it is to be judged ready, from now on: kept with the container, whether or not it runs. A run under
        /// way is judged again when this changes it. Absent: as it is. `invalid` when it cannot be probed so.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<ReadyAsk>,
    },
    /// Sends a signal. Answers nothing.
    #[serde(rename = "container.signal")]
    ContainerSignal {
        /// A name or an id.
        container: String,
        /// `SIGTERM`, `TERM` or `15`.
        signal: String,
    },
    /// Removes a stopped container (`force` stops it first). Answers nothing. The engine's own containers (its
    /// builder, [`crate::labels::MANAGED`]) are refused with `conflict`.
    #[serde(rename = "container.remove")]
    ContainerRemove {
        /// A name or an id.
        container: String,
        /// Stop it first if it runs.
        #[serde(default)]
        force: bool,
        /// Remove its anonymous volumes too.
        #[serde(default)]
        volumes: bool,
    },
    /// Every container, less those the engine runs for itself (its builder, [`crate::labels::MANAGED`]), whose
    /// events are not sent either. Answers a list of [`ContainerView`], from stored state. Never wakes anything.
    #[serde(rename = "container.list")]
    ContainerList,
    /// One container. Answers [`ContainerView`]. Never wakes anything.
    #[serde(rename = "container.inspect")]
    ContainerInspect {
        /// A name or an id.
        container: String,
    },
    /// The container's output. Answers a [`StreamTicket`]; the bytes are on that connection. Reads the stored log
    /// without waking anything; with `follow`, stays open.
    #[serde(rename = "container.logs")]
    ContainerLogs {
        /// A name or an id.
        container: String,
        /// Keep the stream open for new output.
        #[serde(default)]
        follow: bool,
        /// Only this many lines from the end.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tail: Option<u64>,
        /// Put the time each line was written in front of it, as `docker logs -t` does: RFC 3339 in UTC with
        /// nanoseconds, then a space. An engine that does not know the field sends the lines bare.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        timestamps: bool,
    },
    /// The entries of a directory in a container (the app's Files tab), read by the agent from the container's
    /// root, resolved inside it: a container that runs is seen as it sees itself (its volumes and bind mounts in
    /// place), one that does not as its root alone. Works for a container in any phase, asleep or exited included,
    /// without starting it. Answers [`Answer::Files`]. While the VM is not awake it is refused with `conflict`
    /// unless `wake`, which wakes the VM (never the container). Added to protocol 1: an older engine refuses it as
    /// an op it does not know (`invalid`).
    #[serde(rename = "container.files")]
    ContainerFiles {
        /// A name or an id.
        container: String,
        /// An absolute path inside it; `/` is its root.
        path: String,
        /// At most this many entries; absent is [`crate::files::LIST_MOST`], and more than it is that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        most: Option<u32>,
        /// Wake the VM if it sleeps, rather than refuse.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wake: bool,
    },
    /// Part of a regular file in a container, found as `container.files` finds a path (a link at its end is
    /// followed, inside the container). Answers [`Answer::Chunk`]; `invalid` for anything but a regular file. Wakes
    /// nothing unless `wake`, as `container.files`. Added to protocol 1, as `container.files`.
    #[serde(rename = "container.read")]
    ContainerRead {
        /// A name or an id.
        container: String,
        /// An absolute path inside it.
        path: String,
        /// Where to start, in bytes.
        #[serde(default, skip_serializing_if = "is_zero")]
        offset: u64,
        /// How many bytes; more than [`crate::files::READ_MOST`] is that.
        length: u32,
        /// Wake the VM if it sleeps, rather than refuse.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wake: bool,
    },
    /// Runs a command in a running container. Answers a [`StreamTicket`] for its input and output; a
    /// [`EventKind::ExecExited`] says how it ended.
    #[serde(rename = "container.exec")]
    ContainerExec(Box<Exec>),
    /// Attaches to a container's main process. Answers a [`StreamTicket`].
    #[serde(rename = "container.attach")]
    ContainerAttach {
        /// A name or an id.
        container: String,
    },
    /// Tells the engine a terminal's size changed. Answers nothing.
    #[serde(rename = "stream.resize")]
    StreamResize {
        /// The stream's ticket.
        stream: StreamTicket,
        /// Columns.
        cols: u16,
        /// Rows.
        rows: u16,
    },
    /// Makes a volume. Answers [`VolumeView`].
    #[serde(rename = "volume.create")]
    VolumeCreate {
        /// Its name.
        name: String,
        /// Labels.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        labels: BTreeMap<String, String>,
    },
    /// Every volume, less the engine's own ([`crate::labels::MANAGED`]). Answers a list of [`VolumeView`]. Never
    /// wakes anything.
    #[serde(rename = "volume.list")]
    VolumeList,
    /// Removes a volume no container uses. Answers nothing. The engine's own are refused with `conflict`.
    #[serde(rename = "volume.remove")]
    VolumeRemove {
        /// Its name.
        name: String,
    },
    /// What the engine holds on disk, by kind. Answers [`DiskView`]. Never wakes anything, and answers in
    /// milliseconds from kept totals (a slow `df` is a hazard: `spikes/S1-issue-mining.md`, G29).
    #[serde(rename = "disk.usage")]
    DiskUsage,
    /// Gives disk back: every image no container uses, and with `volumes` every volume no container mounts, less
    /// a doze stack's ([`crate::labels::STACK`]) and the engine's own ([`crate::labels::MANAGED`]).
    /// Answers [`DiskReclaimView`], exactly what went (with `dry_run`, what would go, and nothing goes). Does not
    /// wake the VM unless a volume goes while it sleeps.
    #[serde(rename = "disk.reclaim")]
    DiskReclaim {
        /// Only say what would go.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        dry_run: bool,
        /// Volumes too.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        volumes: bool,
    },
}

/// What `container.create` carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Create {
    /// The container's name; absent, the engine makes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The image: a reference or a digest. It must have been pulled.
    pub image: String,
    /// What to run and how.
    #[serde(default)]
    pub request: ContainerRequest,
    /// When it sleeps.
    #[serde(default)]
    pub sleep: Sleep,
    /// The stack it belongs to, if any (a Compose project, a `doze.hcl` stack).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    /// Remove the container when its process exits (`run --rm`). Absent is "keep it", so every line written
    /// before this field existed reads as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_remove: bool,
}

/// What `container.exec` carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exec {
    /// A name or an id.
    pub container: String,
    /// The command line.
    pub argv: Vec<String>,
    /// Extra environment.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// The user; absent is the container's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// The working directory; absent is the container's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    /// Give it a terminal.
    #[serde(default)]
    pub tty: bool,
}

/// When a container sleeps while nothing uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "rule", content = "idle_secs")]
pub enum Sleep {
    /// As the engine's setting says.
    #[default]
    Default,
    /// Never.
    Never,
    /// After this many idle seconds.
    After(u32),
}

/// A frame from the engine: `{"id":7,"ok":{...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// The request this answers.
    pub id: u64,
    /// The answer.
    #[serde(flatten)]
    pub body: FrameBody,
}

/// What a frame says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameBody {
    /// The request worked (a unary op's whole answer; for a stream, that it has begun).
    Ok(Answer),
    /// The request failed. Nothing more follows for this id.
    Err(Fault),
    /// Something happened on a stream.
    Event(Event),
    /// The stream is over. Nothing more follows for this id.
    End {},
}

/// The payload of an `ok`. Which one a request gets is in the request's documentation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(clippy::large_enum_variant)]
// WHY: the engine view grew by its kept last wake; boxing it here would change what every caller of
// `Answer::Engine` writes, for an answer that is made once per request and never stored
pub enum Answer {
    /// Nothing to say beyond "done".
    Done {},
    /// The engine.
    Engine(EngineView),
    /// One container.
    Container(Box<ContainerView>),
    /// Containers.
    Containers(Vec<ContainerView>),
    /// Images.
    Images(Vec<ImageView>),
    /// One volume.
    Volume(VolumeView),
    /// Volumes.
    Volumes(Vec<VolumeView>),
    /// Disk use.
    Disk(DiskView),
    /// Open this stream.
    Stream(StreamTicket),
    /// What `disk.reclaim` removed.
    Reclaimed(DiskReclaimView),
    /// A directory of a container (`container.files`).
    Files(DirListing),
    /// Part of a file of a container (`container.read`).
    Chunk(FileChunk),
    /// The engine's settings (`engine.settings`, `engine.configure`).
    Settings(Box<SettingsView>),
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: serde's skip_serializing_if passes a reference
fn is_zero(n: &u64) -> bool {
    *n == 0
}
