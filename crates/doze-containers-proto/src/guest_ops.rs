//! What the engine asks about a running container beyond its life: its processes, and its files.

use serde::{Deserialize, Serialize};

use crate::common::StreamTicket;

/// One process of a container, as `docker top` needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    /// Its process id as the guest numbers it: what Docker's `PID` column shows.
    pub pid: u32,
    /// Its process id as the container itself numbers it (1 for the first process).
    pub container_pid: u32,
    /// Its parent, as the guest numbers it. The parent of a container's first process and of a process
    /// started with `exec` is a process of the agent's, which is not in the list.
    pub ppid: u32,
    /// The user it runs as (its effective user id). A number: names are in the image's `/etc/passwd`.
    pub uid: u32,
    /// Its effective group id.
    pub gid: u32,
    /// Its state, as the one letter `ps` shows: `R`, `S`, `D`, `Z`, `T`.
    pub state: String,
    /// Its controlling terminal as `ps` names it (`pts/0`), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tty: Option<String>,
    /// CPU time it has used, in user and kernel mode together, in microseconds.
    pub cpu_usec: u64,
    /// When it started, in seconds since the Unix epoch, by the guest's clock.
    pub start_unix_secs: u64,
    /// Its command line, argument by argument. A process without one (a zombie) has its name in square
    /// brackets as the only argument, as `ps` prints it.
    pub command: Vec<String>,
    /// The stream ticket of the `start` or `exec` this process is, when it is one: the container's first
    /// process, or the program an `exec` ran. Its children have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdio: Option<StreamTicket>,
}

/// What is at a path inside a container: what Docker's `X-Docker-Container-Path-Stat` header says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathStat {
    /// The last part of the path that was asked for (`.` for a path that ends in `/.`, `/` for the root).
    pub name: String,
    /// Its size in bytes (for a symbolic link, the length of its target).
    pub size: u64,
    /// Its type and permission bits as Linux has them (`st_mode`). [`PathStat::go_mode`] is the same as Go
    /// writes it, which is what Docker's header carries.
    pub mode: u32,
    /// When it was last modified: seconds since the Unix epoch.
    pub mtime_secs: i64,
    /// The nanoseconds of that time.
    #[serde(default)]
    pub mtime_nanos: u32,
    /// For a symbolic link, where it leads when followed inside the container, as an absolute path of the
    /// container (every link on the way followed, as far as the path exists). Empty for anything else.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link_target: String,
}

impl PathStat {
    /// The mode as Go's `os.FileMode` numbers it (the `mode` of Docker's stat header): the nine permission
    /// bits, and Go's own bits for a directory, a symbolic link, a device, a FIFO, a socket, set-user-id,
    /// set-group-id and sticky.
    #[must_use]
    pub fn go_mode(&self) -> u32 {
        let mut mode = self.mode & 0o777;
        mode |= match self.mode & 0o170_000 {
            0o040_000 => 1 << 31,
            0o120_000 => 1 << 27,
            0o060_000 => 1 << 26,
            0o020_000 => 1 << 26 | 1 << 21,
            0o010_000 => 1 << 25,
            0o140_000 => 1 << 24,
            _ => 0,
        };
        for (linux, go) in [(0o4000, 1 << 23), (0o2000, 1 << 22), (0o1000, 1 << 20)] {
            if self.mode & linux != 0 {
                mode |= go;
            }
        }
        mode
    }
}

/// How a path of a container's writable layer differs from its image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    /// It is in the image and differs, or something under it does (Docker's `C`, kind 0).
    Modified,
    /// It is not in the image (Docker's `A`, kind 1).
    Added,
    /// It is in the image and gone from the container (Docker's `D`, kind 2).
    Deleted,
}

impl ChangeKind {
    /// The number Docker's API gives the kind: 0 modified, 1 added, 2 deleted.
    #[must_use]
    pub fn docker(self) -> u8 {
        match self {
            Self::Modified => 0,
            Self::Added => 1,
            Self::Deleted => 2,
        }
    }
}

/// One difference between a container and its image (`docker diff`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Change {
    /// The absolute path inside the container.
    pub path: String,
    /// What happened to it.
    pub kind: ChangeKind,
}

/// Where a layer's file system comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum LayerSource {
    /// A block device in the guest: an EROFS image attached by the host (`/dev/vdb`, or a virtio serial number).
    Device {
        /// The device, or the serial to find it by.
        device: String,
    },
    /// A file the agent can see (Linux, where there is no VM).
    File {
        /// Its path.
        path: String,
    },
}
