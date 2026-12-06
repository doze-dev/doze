//! Reading a layer: a tar, usually compressed, as a stream of entries that are safe to act on.
//!
//! Nothing here writes to the host's file system. A layer is turned into a file-system image for the guest (a later
//! slice), so a symlink in a layer is data, never followed on the host; what is checked is that every path stays
//! inside the image, since a path is where a hostile layer would aim.

mod path;
mod tar;
mod tee;
mod zstd;

use std::io::{self, BufReader, Read};

use crate::digest::Digest;
use crate::error::Error;
use crate::manifest::LayerKind;

use tee::Tee;

/// Limits on one layer, so a small download cannot cost unbounded disk or memory.
#[derive(Debug, Clone, Copy)]
pub struct LayerLimits {
    /// The most uncompressed bytes.
    pub max_bytes: u64,
    /// The most entries.
    pub max_entries: u64,
    /// The most bytes of extended attributes on one entry.
    pub max_xattr_bytes: usize,
}

impl Default for LayerLimits {
    fn default() -> Self {
        Self {
            max_bytes: 64 << 30,
            max_entries: 4_000_000,
            max_xattr_bytes: 1 << 20,
        }
    }
}

/// What a layer entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file of this many bytes; its contents are the reader given with it.
    File {
        /// Its size.
        size: u64,
    },
    /// A directory.
    Dir,
    /// A symbolic link. The target is whatever the layer says: it is resolved inside the container, never here.
    Symlink {
        /// Where it points.
        target: Vec<u8>,
    },
    /// Another name for a file earlier in this layer.
    Hardlink {
        /// The path of that file, checked like any path.
        target: Vec<u8>,
    },
    /// A character device.
    CharDevice {
        /// Major number.
        major: u32,
        /// Minor number.
        minor: u32,
    },
    /// A block device.
    BlockDevice {
        /// Major number.
        major: u32,
        /// Minor number.
        minor: u32,
    },
    /// A named pipe.
    Fifo,
    /// `.wh.<name>`: the entry's path is a name the lower layers no longer have.
    Whiteout,
    /// `.wh..wh..opq`: the entry's path is a directory whose lower contents are hidden.
    Opaque,
}

/// One entry of a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerEntry {
    /// The path inside the image: bytes, `/` between components, no leading slash, no `.` or `..`. Empty for the root.
    pub path: Vec<u8>,
    /// What it is.
    pub kind: EntryKind,
    /// Permission bits, with setuid, setgid and sticky (`0o7777` at most).
    pub mode: u32,
    /// Owner.
    pub uid: u32,
    /// Group.
    pub gid: u32,
    /// Modification time, seconds since the epoch.
    pub mtime: i64,
    /// Extended attributes, name and value.
    pub xattrs: Vec<(Vec<u8>, Vec<u8>)>,
}

/// What reading a whole layer found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerSummary {
    /// The sha256 of the uncompressed tar: the layer's identity in the image config.
    pub diff_id: Digest,
    /// The size of the uncompressed tar.
    pub uncompressed_bytes: u64,
    /// How many entries were given to the visitor.
    pub entries: u64,
    /// How many were passed over (entry types that mean nothing in an image, such as old aufs bookkeeping).
    pub skipped: u64,
}

/// Reads a layer from `source`, calling `visit` for each entry in order with a reader of its contents (empty unless it
/// is a file), and returns the layer's diff id once every byte has been seen.
///
/// # Errors
/// A damaged archive, a path that leaves the image (`..`), a limit exceeded, or whatever `visit` returns.
pub fn read_layer<R, V>(
    source: R,
    kind: LayerKind,
    limits: &LayerLimits,
    mut visit: V,
) -> Result<LayerSummary, Error>
where
    R: Read,
    V: FnMut(&LayerEntry, &mut dyn Read) -> Result<(), Error>,
{
    let mut tee = Tee::new(plain(source, kind), limits.max_bytes);
    let walked = walk(&mut tee, limits, &mut visit).and_then(|counts| {
        io::copy(&mut tee, &mut io::sink())?;
        Ok(counts)
    });
    if tee.over() {
        return Err(Error::TooLarge {
            what: "layer",
            len: tee.count(),
            max: limits.max_bytes,
        });
    }
    let (entries, skipped) = walked?;
    let (diff_id, uncompressed_bytes) = tee.finish();
    Ok(LayerSummary {
        diff_id,
        uncompressed_bytes,
        entries,
        skipped,
    })
}

fn plain<'a, R: Read + 'a>(source: R, kind: LayerKind) -> Box<dyn Read + 'a> {
    match kind {
        LayerKind::Tar => Box::new(source),
        LayerKind::TarGzip => Box::new(flate2::read::MultiGzDecoder::new(BufReader::new(source))),
        LayerKind::TarZstd => Box::new(zstd::Frames::new(source)),
    }
}

fn walk<V>(tee: &mut Tee<'_>, limits: &LayerLimits, visit: &mut V) -> Result<(u64, u64), Error>
where
    V: FnMut(&LayerEntry, &mut dyn Read) -> Result<(), Error>,
{
    let mut archive = tar::Reader::new(tee, limits.max_xattr_bytes.saturating_add(64 * 1024));
    let (mut entries, mut skipped) = (0u64, 0u64);
    while let Some(member) = archive.next()? {
        match entry_of(member, limits)? {
            Some(entry) => {
                entries += 1;
                if entries > limits.max_entries {
                    return Err(Error::BadLayer(format!(
                        "more than {} entries",
                        limits.max_entries
                    )));
                }
                visit(&entry, &mut archive.body())?;
            }
            None => skipped += 1,
        }
    }
    Ok((entries, skipped))
}

/// The checked form of one archive member, or `None` for one to pass over.
fn entry_of(member: tar::Member, limits: &LayerLimits) -> Result<Option<LayerEntry>, Error> {
    let xattr_bytes: usize = member
        .xattrs
        .iter()
        .map(|(name, value)| name.len() + value.len())
        .sum();
    if xattr_bytes > limits.max_xattr_bytes {
        return Err(Error::BadLayer(
            "extended attributes larger than the limit".into(),
        ));
    }
    let id = |n: u64| {
        u32::try_from(n)
            .map_err(|_| Error::BadLayer(format!("owner or device number {n} is out of range")))
    };
    let path = path::clean(&member.path)?;
    let kind = match member.flag {
        b'0' | 0 | b'7' => EntryKind::File { size: member.size },
        b'5' => EntryKind::Dir,
        b'2' => EntryKind::Symlink {
            target: member.link,
        },
        b'1' => EntryKind::Hardlink {
            target: path::clean(&member.link)?,
        },
        b'3' => EntryKind::CharDevice {
            major: id(member.major)?,
            minor: id(member.minor)?,
        },
        b'4' => EntryKind::BlockDevice {
            major: id(member.major)?,
            minor: id(member.minor)?,
        },
        b'6' => EntryKind::Fifo,
        _ => return Ok(None),
    };
    let (path, kind) = match path::whiteout(&path) {
        path::Marker::None => (path, kind),
        path::Marker::Whiteout(gone) => (gone, EntryKind::Whiteout),
        path::Marker::Opaque(dir) => (dir, EntryKind::Opaque),
        path::Marker::Bookkeeping => return Ok(None),
    };
    Ok(Some(LayerEntry {
        path,
        kind,
        mode: u32::try_from(member.mode & 0o7777).unwrap_or(0),
        uid: id(member.uid)?,
        gid: id(member.gid)?,
        mtime: member.mtime,
        xattrs: member.xattrs,
    }))
}
