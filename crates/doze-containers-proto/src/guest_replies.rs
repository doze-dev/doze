//! What the agent sends the engine: its first frame, the answers to requests, and the events it reports unasked.

use serde::{Deserialize, Serialize};

use crate::common::{Fault, StreamTicket};
use crate::files::{DirListing, FileChunk};
use crate::guest_host::{Raised, ShareListing};
use crate::guest_net::{NetworkListing, UplinkInfo};
use crate::guest_ops::{Change, PathStat, ProcessInfo};

/// What the agent says about itself in its first frame after the hello, so the engine can refuse early and by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// `uname -r`.
    pub kernel: String,
    /// Kernel features the agent looked for and found: `erofs`, `overlayfs`, `cgroup2`, `cgroup.freeze`,
    /// `seccomp`, `userns`, `virtiofs`, `binfmt_misc`.
    pub features: Vec<String>,
    /// Architectures it can run: its own, and others through Rosetta or QEMU.
    pub architectures: Vec<String>,
    /// CPUs it sees.
    pub cpus: u32,
    /// Memory it sees, in bytes.
    pub memory_bytes: u64,
}

/// A frame from the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Frame {
    /// The agent's first frame after the hello.
    Ready(Capabilities),
    /// The agent's first frame after the hello when it cannot run containers here: sent in place of `ready`.
    /// Every request after it is answered with the same fault.
    #[serde(rename = "not-ready")]
    NotReady {
        /// The kernel features that are missing, by the names `ready` would have listed them under.
        missing: Vec<String>,
        /// The same as a sentence, with what to do about it.
        fault: Fault,
    },
    /// A request worked.
    Ok {
        /// The request.
        id: u64,
        /// Its answer.
        answer: Answer,
    },
    /// A request failed.
    Err {
        /// The request.
        id: u64,
        /// Why.
        fault: Fault,
    },
    /// Something happened that no request asked about.
    Event(Event),
}

/// The payload of an `ok`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    /// Done.
    Done {},
    /// A process is running.
    Started {
        /// Its process id in the guest.
        pid: u32,
    },
    /// Use, by container.
    Stats(Vec<ContainerStats>),
    /// What the agent holds, by container.
    Listed(Vec<Listing>),
    /// The volumes, and how full the disk they are on is.
    Volumes {
        /// Each volume, by name.
        volumes: Vec<VolumeListing>,
        /// The size of the data disk's file system, in bytes.
        disk_bytes: u64,
        /// What is free on it for containers, in bytes.
        disk_free_bytes: u64,
    },
    /// The volumes a `volume-prune` removed.
    Pruned(Vec<String>),
    /// What a `trim` gave back.
    Trimmed {
        /// The bytes the file system passed to the device as free (an upper bound of what the host frees).
        bytes: u64,
    },
    /// The VM's own interface.
    Uplink(UplinkInfo),
    /// The networks.
    Networks(Vec<NetworkListing>),
    /// The shares.
    Shares(Vec<ShareListing>),
    /// What a `file-events` request did.
    Raised(Raised),
    /// A container's processes.
    Processes(Vec<ProcessInfo>),
    /// A container's listening TCP ports, lowest first.
    Listening(Vec<u16>),
    /// A container's listening TCP ports, split by who reaches them.
    Listeners(crate::guest_listen::Listeners),
    /// The cgroup files an `update` wrote, in the order it wrote them.
    Updated(Vec<String>),
    /// What is at a path inside a container.
    Path(PathStat),
    /// How a container differs from its image.
    Changes(Vec<Change>),
    /// A directory of a container (`list-dir`).
    Files(DirListing),
    /// Part of a file of a container (`read-file`).
    Chunk(FileChunk),
}

fn yes() -> bool {
    true
}

/// One volume on the data disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeListing {
    /// Its name.
    pub name: String,
    /// The containers the agent holds that mount it.
    #[serde(default)]
    pub used_by: Vec<String>,
    /// The disk space its files take, in bytes, when sizes were asked for: the sum of their allocated blocks,
    /// found by walking them. The walk stops after a fixed number of files, and `complete` is then false and
    /// this is a lower bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Whether `bytes` counts every file.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub complete: bool,
    /// Whether it was made anonymous (Docker's label `com.docker.volume.anonymous`): what `docker volume prune`
    /// removes without `--all`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub anonymous: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: the signature serde's `skip_serializing_if` calls
fn is_false(b: &bool) -> bool {
    !*b
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: the signature serde's `skip_serializing_if` calls
fn is_true(b: &bool) -> bool {
    *b
}

/// Where a container is in its life, as the agent sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContainerState {
    /// Its root is made; nothing has been started.
    Prepared,
    /// Its first process runs.
    Running,
    /// Its first process runs and its cgroup is frozen.
    Paused,
    /// Its first process has ended; it can be started again or released.
    Exited,
}

/// One container the agent holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    /// The container's id.
    pub container: String,
    /// Where it is in its life.
    pub state: ContainerState,
    /// How its first process last ended, once it has: the exit code and whether the kernel killed it for memory.
    /// The same as the `exited` event said, for an engine that was not there to hear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exited: Option<(i32, bool)>,
    /// The processes of it that still run: the first, and any started with `exec`.
    #[serde(default)]
    pub processes: Vec<ProcessListing>,
}

/// One running process of a container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessListing {
    /// Its stream, which says which process.
    pub stdio: StreamTicket,
    /// Its process id in the guest.
    pub pid: u32,
    /// Whether it is the container's first process.
    pub first: bool,
    /// Bytes of its output held for a stream connection that is not there.
    #[serde(default)]
    pub buffered_bytes: u64,
    /// Bytes of its output thrown away because nobody was connected and the buffer was full.
    #[serde(default)]
    pub dropped_bytes: u64,
}

/// How a container is asked to end: its own stop signal, and how long it then has before it is killed. One rule for a
/// stop, a sleep, a restart and a shutdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopRule {
    /// The signal's number, as Linux has them (15 is SIGTERM).
    pub signal: i32,
    /// Seconds from the signal to the kill.
    pub grace_secs: u32,
}

impl Default for StopRule {
    /// SIGTERM and ten seconds, as Docker has it for a container that names neither.
    fn default() -> Self {
        Self {
            signal: 15,
            grace_secs: 10,
        }
    }
}

/// What one container uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerStats {
    /// The container's id.
    pub container: String,
    /// Memory in bytes (`memory.current`).
    pub memory_bytes: u64,
    /// CPU time used, in microseconds (`cpu.stat` usage_usec).
    pub cpu_usec: u64,
    /// Processes (`pids.current`).
    pub pids: u32,
    /// Bytes received over the container's own interfaces (each veth's other end, counted by the guest's
    /// kernel), since it started. Absent for a container in the guest's namespace or in none, and from an agent
    /// that does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx_bytes: Option<u64>,
    /// Bytes sent, as `rx_bytes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx_bytes: Option<u64>,
    /// Bytes its processes have read from the disk since it started (`io.stat` rbytes, over all devices). Absent where
    /// the kernel does not count them, and from an agent that does not ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_bytes: Option<u64>,
    /// Bytes written to the disk for it (`io.stat` wbytes), as `read_bytes`. A write that waits in the page cache is
    /// counted when the kernel writes it out, so a steady writer shows in bursts, half a minute apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_bytes: Option<u64>,
}

/// What the agent reports unasked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "event")]
pub enum Event {
    /// A process started with `start` or `exec` ended.
    Exited {
        /// The container's id.
        container: String,
        /// The process's stream, which says which process.
        stdio: StreamTicket,
        /// Its exit code, as a shell would report it (128 plus the signal for a kill).
        exit_code: i32,
        /// The kernel killed it for memory.
        #[serde(default)]
        oom: bool,
        /// Bytes of its output that were thrown away because no stream connection was there to take them and
        /// the agent's buffer for the stream was full.
        #[serde(default, skip_serializing_if = "is_zero")]
        dropped_bytes: u64,
    },
    /// The guest is short of memory: the engine may grow it or tell the person.
    Pressure {
        /// `some` or `full`, as the kernel's pressure files name them.
        level: String,
    },
    /// A program in a container connected to the engine's socket (a path named by `engine-sockets` that the
    /// container's plan bound in), or to one of its `engine-ports`. The connection waits, untouched, for the
    /// engine to open a stream connection with this ticket; from then on that stream is the connection's bytes
    /// both ways, with half-close, exactly as for `dial` in the other direction. One that nobody comes for is
    /// closed after 30 seconds.
    SocketConnection {
        /// The socket's path on the host, as `engine-sockets` named it; for a connection to an `engine-ports`
        /// port, that port's `name`.
        socket: String,
        /// The ticket to connect to the stream port with. The agent makes it; it begins `engine-socket.`.
        stdio: StreamTicket,
        /// The container the connecting process is in, when the agent could tell.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
    },
    /// The data disk became full, or has room again. Sent when that changes, not at intervals: once with
    /// `full: true` when what is free for containers falls under the agent's lower mark (their writes fail or
    /// are about to), and once with `full: false` when it has risen over the higher mark. Between the two
    /// marks nothing is sent. An engine that was not connected gets it with the other kept events;
    /// `volume-list` says the level at any time.
    Disk {
        /// Whether it is full.
        full: bool,
        /// The size of the data disk's file system, in bytes.
        disk_bytes: u64,
        /// What is free on it for containers, in bytes.
        disk_free_bytes: u64,
    },
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: the signature serde's `skip_serializing_if` calls
fn is_zero(n: &u64) -> bool {
    *n == 0
}
