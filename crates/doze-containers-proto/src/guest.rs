//! The guest protocol: what the engine asks of the agent that is PID 1 in the VM (or a child of the engine on Linux).
//!
//! The agent holds no policy and no state that the engine could not rebuild: it is told what to mount and what to
//! start, and it reports what exits. If it dies, the VM is restarted and the engine tells it everything again.

use doze_runspec::RunPlan;
use doze_runspec::net::{DnsView, Interface, Policy, Route};

pub use crate::guest_dial::{DIAL_CONNECTED, PortDial};
pub use crate::guest_host::{EnginePort, Raised, ShareListing, ShareSpec};
pub use crate::guest_listen::{LISTENERS_FEATURE, LISTENING_FEATURE, LISTENING_MOST, Listeners};
pub use crate::guest_net::{NetworkListing, NetworkSpec, UplinkInfo};
pub use crate::guest_ops::{Change, ChangeKind, LayerSource, PathStat, ProcessInfo};
pub use crate::guest_replies::{
    Answer, Capabilities, ContainerState, ContainerStats, Event, Frame, Listing, ProcessListing,
    StopRule, VolumeListing,
};
use serde::{Deserialize, Serialize};

use crate::common::StreamTicket;
pub use crate::files::{DirListing, FileChunk, ListDir, ReadFile};

/// A request to the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Chosen by the engine; unique among requests in flight.
    pub id: u64,
    /// What is asked.
    #[serde(flatten)]
    pub op: Op,
}

/// Everything the agent can be asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Op {
    /// Makes a container's root: the layers (lowest first) under a writable directory. Answers `done`.
    Prepare {
        /// The container's id.
        container: String,
        /// Its image's layers, lowest first.
        layers: Vec<LayerSource>,
        /// Whether the root is read-only.
        #[serde(default)]
        read_only: bool,
    },
    /// Starts the container's process in new namespaces and its own cgroup. Answers [`Answer::Started`]; an
    /// [`Event::Exited`] follows when it ends.
    Start {
        /// The container's id; it must be prepared.
        container: String,
        /// Everything to carry out: the process, the mounts, the cgroup files, the capabilities, the device
        /// rules, the limits, the generated files. All of it was decided on the host by `doze-runspec`; the agent
        /// does as it says and decides nothing. A `start` without one is refused with [`ErrorCode::Protocol`].
        ///
        /// [`ErrorCode::Protocol`]: crate::ErrorCode::Protocol
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<Box<RunPlan>>,
        /// The signal that asks it to end ([`StopRule`]), for the one time the agent does that itself: when it shuts
        /// down with the container running. Two numbers and not a rule within the request: the agent's reader of one
        /// more object is 6 KB of the guest.
        #[serde(default = "stop_signal")]
        stop_signal: i32,
        /// The seconds it then has.
        #[serde(default = "stop_secs")]
        stop_secs: u32,
        /// The stream for its standard input, output and error.
        stdio: StreamTicket,
    },
    /// Runs another process inside a running container. Answers [`Answer::Started`].
    Exec {
        /// The container's id.
        container: String,
        /// The process and its user, capabilities and limits, planned as for `start`; the plan's mounts and
        /// cgroup files are not used, because the container has them already. Refused without one, as `start` is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<Box<RunPlan>>,
        /// The stream for its input and output.
        stdio: StreamTicket,
    },
    /// Sends a signal to the container's first process (or all of them). Answers `done`.
    Signal {
        /// The container's id.
        container: String,
        /// The signal's number on Linux.
        signal: i32,
        /// Every process in the container, not only the first.
        #[serde(default)]
        all: bool,
    },
    /// Freezes the container's cgroup: its memory stays, its CPU use stops. Answers `done`.
    Freeze {
        /// The container's id.
        container: String,
    },
    /// Thaws it. Answers `done`, and the container runs as soon as it does.
    Thaw {
        /// The container's id.
        container: String,
    },
    /// Removes what `prepare` made, once the container has exited. Answers `done`.
    Release {
        /// The container's id.
        container: String,
        /// The container's own anonymous volumes, to remove with it (`docker rm -v`): the engine knows which
        /// they are. Each is removed if it was made anonymous and no other container the agent holds mounts
        /// it; one that is in use, is not there or was made with a name is left, and that is not an error, as
        /// under Docker. Without this a release removes no volume.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        volumes: Vec<String>,
    },
    /// A terminal's size changed. Answers `done`.
    Resize {
        /// The process's stream.
        stdio: StreamTicket,
        /// Columns.
        cols: u16,
        /// Rows.
        rows: u16,
    },
    /// Sets the guest's clock: sent after every host wake, because a suspended VM's clock stops (G27).
    SetClock {
        /// Nanoseconds since the Unix epoch.
        unix_nanos: u64,
    },
    /// What every container uses. Answers [`Answer::Stats`].
    Stats,
    /// Every container the agent holds and every process it has started that still runs: what an engine that has
    /// been away needs to reconcile. Answers [`Answer::Listed`].
    List,
    /// Makes an empty volume on the data disk. Answers `done`, or `unchanged` if there is one of that name.
    /// (Labels, drivers and options are the engine's to keep; the agent holds a directory and nothing about it.)
    VolumeCreate {
        /// Its name: `[a-zA-Z0-9][a-zA-Z0-9_.-]*`, as Docker has it.
        name: String,
        /// The owner of its root directory.
        #[serde(default)]
        uid: u32,
        /// The group of its root directory.
        #[serde(default)]
        gid: u32,
        /// The permission bits of its root directory; Docker's are 0755.
        #[serde(default = "volume_mode")]
        mode: u32,
        /// Whether it is an anonymous volume: one the engine made for `docker run -v /path`, for an image's
        /// `VOLUME`, or for a `docker volume create` without a name, under a name the engine drew (64 hex
        /// digits, as Docker's are). The agent keeps the mark with the volume and says it in `volume-list`;
        /// nothing else about the volume differs.
        #[serde(default, skip_serializing_if = "is_false")]
        anonymous: bool,
    },
    /// Removes a volume and everything in it. Refused with `conflict` while a container the agent holds mounts
    /// it. Answers `done`.
    VolumeRemove {
        /// Its name.
        name: String,
    },
    /// Removes each of the volumes named that no container mounts. Answers [`Answer::Pruned`] with the ones
    /// removed; the others are left as they were, in use or not there.
    VolumePrune {
        /// The names to try.
        names: Vec<String>,
    },
    /// The volumes on the data disk. Answers [`Answer::Volumes`].
    VolumeList {
        /// Whether to measure each volume's size, which costs a walk of its files (bounded: see
        /// [`VolumeListing::bytes`]).
        #[serde(default)]
        sizes: bool,
    },
    /// Gives the data disk's free space back to the host now: a trim of the whole file system (the disk is not
    /// mounted with `discard`; the agent also trims by itself once deletes settle, and every ten minutes). Answers
    /// [`Answer::Trimmed`]; `unsupported` without a data disk.
    Trim,
    /// What the VM's own network interface got from DHCP. Answers [`Answer::Uplink`] at once, whether or not
    /// the lease has arrived.
    Uplink,
    /// Makes a network: a bridge device in the VM with the given addresses. Answers `done`, or `unchanged` if
    /// there is one of that name with the same settings.
    NetworkCreate(NetworkSpec),
    /// Removes a network's bridge. Refused with `conflict` while a container has an interface on it.
    NetworkRemove {
        /// The network's name.
        name: String,
    },
    /// The networks the agent holds. Answers [`Answer::Networks`].
    NetworkList,
    /// Gives a RUNNING container one more interface, as `docker network connect` does. Answers `done`.
    NetworkConnect {
        /// The container.
        container: String,
        /// The interface to make, exactly as in a plan.
        interface: Interface,
        /// The container's default routes after the change (all of them, replacing what it has).
        #[serde(default)]
        routes: Vec<Route>,
        /// Its `/etc/hosts` after the change, when it is the container's own file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hosts: Option<String>,
        /// Its `/etc/resolv.conf` after the change, likewise: a container that was on the default bridge alone
        /// and joins a user-defined network gets the embedded server's address, and loses it the other way.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resolv_conf: Option<String>,
    },
    /// Takes an interface away from a running container. Answers `done`.
    NetworkDisconnect {
        /// The container.
        container: String,
        /// The interface's name inside the container (`eth1`).
        interface: String,
        /// The container's default routes after the change.
        #[serde(default)]
        routes: Vec<Route>,
        /// Its `/etc/hosts` after the change.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hosts: Option<String>,
        /// Its `/etc/resolv.conf` after the change, likewise: a container that was on the default bridge alone
        /// and joins a user-defined network gets the embedded server's address, and loses it the other way.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resolv_conf: Option<String>,
    },
    /// Replaces what the DNS server at 127.0.0.11 answers for a container: containers came or went. Questions
    /// being asked upstream at that moment are answered as they were asked. Answers `done`.
    DnsReplace {
        /// The container.
        container: String,
        /// Its view from now on.
        view: DnsView,
    },
    /// Replaces the firewall with the rules for this policy, in one transaction: there is no moment with the
    /// old rules gone and the new ones not there. Answers `done`.
    Firewall {
        /// Every network, every published port, and the VM's own addresses.
        policy: Policy,
    },
    /// Opens a TCP connection from the agent to a port of a container, at the container's own address, and
    /// makes it the byte stream of `stdio`: the engine connects to the stream port with that ticket and has
    /// the connection, raw, both ways, with half-close. This is how the engine serves a published port on the
    /// host's `localhost` without any address of the guest being reachable. Answers `done` once connected;
    /// `host` with the refusal otherwise.
    ///
    /// With `protocol` `"udp"` the agent makes a UDP socket connected to that port instead, and the stream
    /// carries datagrams: each with its length before it in two bytes, big-endian, the same both ways. The
    /// longest datagram is 65,507 bytes; a length above that ends the stream. There is no half-close: the
    /// stream ends when the engine closes it, or when no datagram has passed either way for 90 seconds.
    /// Answers `done` once the socket is made (nothing is sent, so a port nobody listens on is not noticed).
    Dial {
        /// The container.
        container: String,
        /// The port inside it.
        port: u16,
        /// The address to connect to; the container's first IPv4 address when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<std::net::IpAddr>,
        /// The ticket of the stream.
        stdio: StreamTicket,
        /// `"tcp"` or `"udp"`; TCP when absent. Anything else is refused as `invalid`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol: Option<String>,
        /// For TCP: how long, in milliseconds, the port may take to begin listening (a container just started
        /// or just woken). With it the answer is `done` at once, the agent keeps connecting in the guest until the
        /// port listens or the time is up, and the stream connection's answer (the agent's hello, or an `err`)
        /// says which. Absent or 0: one attempt, and the answer to `dial` says whether it connected.
        #[serde(default, skip_serializing_if = "is_zero")]
        wait_ms: u64,
    },
    /// Tells the agent that a directory of the host is visible in the VM (a virtio-fs device, or one
    /// directory of a device that shows several). The agent mounts the device if it has not, checks that
    /// the directory is there, and from then on makes bind mounts whose source is at or under the
    /// directory. In the VM a bind source outside every share is refused by name. Answers `done`, or
    /// `unchanged` for a share it holds already.
    ShareAdd(ShareSpec),
    /// Forgets a share. Refused with `conflict` while a container the agent holds binds from it. Answers
    /// `done`.
    ShareRemove {
        /// The share's directory on the host, as it was added.
        host_path: String,
    },
    /// The shares the agent holds. Answers [`Answer::Shares`].
    ShareList,
    /// Names the paths of the host at which the engine's own API socket is found (Docker's
    /// `/var/run/docker.sock`, and any other path the engine listens on). A bind mount whose source is one
    /// of them is not looked for in a share: the container gets a Unix socket of the agent's, and each
    /// connection made to it is announced with [`Event::SocketConnection`] and handed to the engine as a
    /// stream. The list replaces the one before it. Answers `done`.
    EngineSockets {
        /// The socket paths on the host.
        paths: Vec<String>,
    },
    /// Gives a running container TCP ports that lead to the engine: for each, the agent listens on
    /// `127.0.0.1:<port>` inside that container's network namespace (never on another address, never in the
    /// guest's own namespace), and each connection made to it is announced with [`Event::SocketConnection`]
    /// whose `socket` is the port's `name`, and handed to the engine as a stream, exactly as a connection to an
    /// engine socket is. This is how a program in a container that speaks only TCP (BuildKit pushing to the
    /// engine's registry) reaches the engine with no listener on the host and none on any network.
    ///
    /// The list replaces the container's list before it; an empty list closes its listeners. A listener lives
    /// no longer than the container's process: it is closed when the process exits, when the container is
    /// released, and with everything else when the agent ends (the VM sleeps). A container started again is
    /// given its ports again; none is restored by the agent. Refused with `not-found` for a container that is
    /// not running, and `host` for a port that cannot be bound there (the container listens on it itself).
    /// Answers `done`.
    EnginePorts {
        /// The container.
        container: String,
        /// The ports, and the name each connection is announced under.
        ports: Vec<EnginePort>,
    },
    /// Files changed on the host. The guest's kernel is not told when a shared file changes under it, so a
    /// program in a container that watches files (inotify) would hear nothing: for each path the agent
    /// raises a modify event on the file as the guest sees it, without changing it, or on the nearest
    /// directory above it that is still there if the path is gone. Answers [`Answer::Raised`].
    FileEvents {
        /// The paths on the host that changed.
        paths: Vec<String>,
    },
    /// A running container's listening TCP ports, from its own network namespace: those on every address or on
    /// one of its interfaces', not those on its loopback alone, lowest first, at most [`LISTENING_MOST`]. Answers
    /// [`Answer::Listening`]; asked only of an agent with [`LISTENING_FEATURE`].
    Listening {
        /// The container.
        container: String,
    },
    /// A running container's listening TCP ports, from its own network namespace, split by who reaches them:
    /// those on every address or one of its interfaces', and those on its loopback alone (a dev server on
    /// 127.0.0.1), each lowest first, at most [`LISTENING_MOST`]. Answers [`Answer::Listeners`]; asked only of an
    /// agent with [`LISTENERS_FEATURE`].
    Listeners {
        /// The container.
        container: String,
    },
    /// The processes of a running container, for `docker top`: every process in its cgroup that it can see
    /// itself. Answers [`Answer::Processes`].
    Top {
        /// The container's id.
        container: String,
    },
    /// Sends a signal to ONE process: the one a `start` or an `exec` made, named by its stream ticket (for
    /// an `exec`, the program itself, not its children). `signal` reaches a container's first process or all
    /// of them; this is how an `exec` that hangs, a health probe above all, is stopped. Answers `done`;
    /// `not-found` when no process has the ticket or the process has just ended.
    SignalProcess {
        /// The process's stream.
        stdio: StreamTicket,
        /// The signal's number on Linux.
        signal: i32,
    },
    /// Changes the limits of a running container (`docker update`): `files` is the whole of a new plan's
    /// cgroup files (`RunPlan::cgroup.files`), and the agent writes the ones that differ from what the
    /// container has, putting back the default of a limit the new plan no longer names. A file that is no
    /// limit a running container can be given (anything of `cgroup.*`, a file the agent does not know the
    /// default of) refuses the whole request by its name before anything is written; if the kernel refuses
    /// a value, the files already written are put back. Answers [`Answer::Updated`] with the names of the
    /// files written, in order; `conflict` for a container that is not running (the engine keeps the
    /// limits, and the next `start` carries them).
    Update {
        /// The container's id.
        container: String,
        /// Every cgroup file of the new plan and its content.
        files: Vec<(String, String)>,
    },
    /// What is at a path inside a container (Docker's `HEAD /containers/ID/archive`). The path is resolved
    /// inside the container's root: a symbolic link or a `..` leads nowhere else. The last part of the path
    /// is not followed if it is a symbolic link, unless the path ends in a slash or `/.`. Works for a
    /// container that runs (it then sees the container's volumes and bind mounts) and for one that is
    /// prepared or has exited (its root alone). Answers [`Answer::Path`]; `not-found` in Docker's words when
    /// nothing is there.
    ArchiveStat {
        /// The container's id.
        container: String,
        /// The path inside it.
        path: String,
    },
    /// Reads a path out of a container as a tar archive (Docker's `GET /containers/ID/archive`): a file, or
    /// a directory with everything under it, named from the last part of the path as Docker names them.
    /// Answers [`Answer::Path`] at once, as `archive-stat` would; the archive is then the bytes of the
    /// stream `stdio`, which the engine connects to as it does for `dial`. An archive that was cut short
    /// lacks its end marker (two blocks of zeros). Nothing is read until the engine has connected, and a
    /// ticket nobody comes for is dropped after 30 seconds.
    ArchiveGet {
        /// The container's id.
        container: String,
        /// The path inside it.
        path: String,
        /// The ticket of the stream that carries the archive.
        stdio: StreamTicket,
    },
    /// Unpacks a tar archive into a directory of a container (Docker's `PUT /containers/ID/archive`). The
    /// directory must exist; it is found as `archive-stat` finds a path, except that a symbolic link at its
    /// end is followed. Answers `done` once the directory is found and may be written; the engine then
    /// connects to the stream `stdio`, writes the archive and half-closes, and reads one line back: an `ok`
    /// frame with id 0 when all of it was unpacked, or an `err` frame with id 0 and why not (what was
    /// unpacked before the failure stays). No entry is written outside the container's root, whatever its
    /// name or the links on its way; an entry whose name or link target leaves the directory is refused as
    /// Docker refuses it.
    ArchivePut {
        /// The container's id.
        container: String,
        /// The directory inside it.
        path: String,
        /// The ticket of the stream that carries the archive.
        stdio: StreamTicket,
        /// Refuse to replace a directory with something that is not one, or the other way round (Docker's
        /// `noOverwriteDirNonDir`).
        #[serde(default, skip_serializing_if = "is_false")]
        no_overwrite_dir_non_dir: bool,
        /// Give everything unpacked to this user instead of the owners the archive names (Docker's
        /// `copyUIDGID`): a user as a plan names one (`name`, `uid`, `uid:gid`, `name:group`), looked up in
        /// the container's own `/etc/passwd` and `/etc/group`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chown: Option<String>,
    },
    /// Reads a container's whole root file system out as a tar archive (`docker export`): the image and the
    /// writable layer, without what is mounted into the container (a mount point is an empty directory or
    /// file). Answers `done`; the archive is the bytes of the stream `stdio`, as for `archive-get`.
    Export {
        /// The container's id.
        container: String,
        /// The ticket of the stream that carries the archive.
        stdio: StreamTicket,
    },
    /// How a container's writable layer differs from its image (`docker diff`). Without `stdio`, answers
    /// [`Answer::Changes`], sorted by path; a list too long for one frame is refused as `invalid`, and
    /// says so. With `stdio`, answers `done`, and the stream carries the list, one [`Change`] as JSON on
    /// each line, and then ends.
    Changes {
        /// The container's id.
        container: String,
        /// The ticket of a stream to send the list on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stdio: Option<StreamTicket>,
    },
    /// The entries of a directory of a held container, running or not ([`crate::files`]). Answers
    /// [`Answer::Files`]; `not-found` as `archive-stat`, `invalid` for what is not a directory.
    ListDir(ListDir),
    /// Part of a regular file of a held container. Answers [`Answer::Chunk`]; `invalid` for anything else.
    ReadFile(ReadFile),
    /// Ends what still runs, flushes disks and stops; the VM is about to be shut down. Each container is asked to end by
    /// its own stop signal and has its own time for it, [`SHUTDOWN_SECS`] at the most, before it is killed. Answers
    /// `done` as its last frame.
    Shutdown,
}

/// The longest a [`Op::Shutdown`] waits for containers that were asked to end. Whoever sends one with containers running
/// gives the guest this and two seconds more, to kill the rest, unmount and power off.
pub const SHUTDOWN_SECS: u32 = 8;

fn stop_signal() -> i32 {
    StopRule::default().signal
}

fn stop_secs() -> u32 {
    StopRule::default().grace_secs
}

fn volume_mode() -> u32 {
    0o755
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: the signature serde's `skip_serializing_if` calls
fn is_false(b: &bool) -> bool {
    !*b
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: the signature serde's `skip_serializing_if` calls
fn is_zero(n: &u64) -> bool {
    *n == 0
}
