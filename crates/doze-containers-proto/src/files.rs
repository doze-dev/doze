//! A container's files as a person browses them: a directory's entries, and part of a file. Both protocols carry
//! the same types: the control protocol's `container.files` and `container.read` (the app's Files tab), and the
//! guest protocol's `list-dir` and `read-file`, which the engine asks the agent for them.
//!
//! The agent reads the container's root itself, not through a program in the container, so a minimal image (one
//! with no `ls` or `cat`, or no shell at all) is browsed as easily as any. Every path is resolved inside the
//! container's root, as `archive-stat` resolves one: no `..` and no symbolic link leads out of it. Reading is all
//! these requests do: nothing is written, made, moved or removed.
//!
//! A file's bytes travel in the answer, as base64, against the rule that bytes go on stream connections: a read
//! is bounded ([`READ_MOST`]), its answer is well under the line limit, and a person's preview or a save in pieces
//! needs no second connection. A whole file is read in pieces, each saying the file's size and time, so a reader
//! can tell when it changed between them.

use doze_order::Order;
use serde::{Deserialize, Serialize};

/// The most entries one listing carries: a directory with more says how many it has ([`DirListing::total`]) and
/// carries the first of them in its order (directories first, then by name).
pub const LIST_MOST: u32 = 2000;

/// The most bytes one read carries: as base64, about 683 KiB, under the protocol's line limit with room to spare.
pub const READ_MOST: u32 = 512 * 1024;

/// How the engine's refusal of `container.files` or `container.read` without `wake` begins while the VM is not
/// awake (its code is `conflict`): a client tells it from any other conflict by these words, and offers a wake.
pub const ASLEEP: &str = "the containers VM is asleep";

/// What a directory entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A directory.
    Dir,
    /// A symbolic link.
    Link,
    /// Anything else: a device, a FIFO, a socket. Never read.
    Other,
}

/// One entry of a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEntry {
    /// Its name, as text (a name that is not UTF-8 has its odd bytes replaced, and may not be asked for again).
    pub name: String,
    /// What it is; a link is a link, whatever it leads to.
    pub kind: EntryKind,
    /// Its size in bytes (for a link, the length of its target; for a directory, what the file system says).
    pub size: u64,
    /// Its type and permission bits, as Linux has them (`st_mode`).
    pub mode: u32,
    /// When it was last modified: seconds since the Unix epoch.
    pub mtime_secs: i64,
    /// For a link, its target as written in it (`../lib/libc.so.6`). Absent for anything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// For a link, what it leads to when followed inside the container (never [`EntryKind::Link`]). Absent for
    /// anything else, and for a link that leads nowhere (nothing there, or a loop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leads_to: Option<EntryKind>,
}

impl DirEntry {
    /// Whether opening it lists a directory: a directory, or a link that leads to one.
    #[must_use]
    pub fn opens(&self) -> bool {
        self.kind == EntryKind::Dir || self.leads_to == Some(EntryKind::Dir)
    }
}

/// A directory's entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirListing {
    /// The directory as found: absolute, with every link on the way followed inside the container (`/lib` that
    /// is a link to `usr/lib` is listed as `/usr/lib`).
    pub path: String,
    /// Its entries, directories (and links to them) first, then everything else, each by name; at most what
    /// was asked for, and never more than [`LIST_MOST`]. `.` and `..` are not among them.
    pub entries: Vec<DirEntry>,
    /// How many entries the directory has: more than `entries` holds when it was cut short.
    pub total: u32,
}

impl DirListing {
    /// Whether the directory has entries the listing does not carry.
    #[must_use]
    pub fn more(&self) -> bool {
        usize::try_from(self.total).map_or(true, |total| total > self.entries.len())
    }
}

/// Part of a regular file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChunk {
    /// The file as found: absolute, every link followed inside the container.
    pub path: String,
    /// The whole file's size in bytes, when this part was read.
    pub size: u64,
    /// When it was last modified, when this part was read: seconds since the Unix epoch.
    pub mtime_secs: i64,
    /// The nanoseconds of that time: two reads of a file that changed in between differ here at least.
    #[serde(default)]
    pub mtime_nanos: u32,
    /// Where this part starts.
    pub offset: u64,
    /// The bytes: as many as were asked for, fewer at the file's end (none at or past it).
    #[serde(with = "base64_bytes")]
    pub bytes: Vec<u8>,
}

impl FileChunk {
    /// Whether this part reaches the end of the file.
    #[must_use]
    pub fn at_end(&self) -> bool {
        self.offset.saturating_add(self.bytes.len() as u64) >= self.size
    }
}

/// Bytes as standard base64 text.
mod base64_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&crate::b64::encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(from)?;
        crate::b64::decode(&text).map_err(serde::de::Error::custom)
    }
}

/// The guest protocol's `list-dir`: a held container's directory, read as `archive-stat` reads a path (a link at
/// its end is followed, inside the container).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDir {
    /// The container's id.
    pub container: String,
    /// An absolute path inside it.
    pub path: String,
    /// At most this many entries; absent is [`LIST_MOST`], and more than it is that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u32>,
}

/// The guest protocol's `read-file`: part of a held container's regular file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadFile {
    /// The container's id.
    pub container: String,
    /// An absolute path inside it.
    pub path: String,
    /// Where to start, in bytes.
    #[serde(default)]
    pub offset: u64,
    /// How many bytes; more than [`READ_MOST`] is that.
    pub length: u32,
}

/// Orders entries as a listing carries them: directories (and links to them) first, then by name, byte by byte.
pub fn sort_entries(entries: &mut [DirEntry]) {
    entries.order_by(|a, b| b.opens().cmp(&a.opens()).then_with(|| a.name.cmp(&b.name)));
}
