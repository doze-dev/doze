//! From layer entries to the tree, with file contents streamed into the image on the way.

use std::collections::BTreeMap;
use std::io::Read;
use std::ops::Bound;

use doze_fs::fs::FsFile;

use super::DirIndex;
use super::format::{BLOCK, INODE, NO_BLOCK, Xattr, rdev, xattr_len};
use super::out::Out;
use super::tree::{Kind, Meta, Node, ROOT, Tree};
use crate::error::Error;
use crate::layer::{EntryKind, LayerEntry};

/// The most bytes of file tails held in memory at once; past it, tails go into blocks of their own.
const TAIL_BUDGET: u64 = 64 << 20;
const COPY: usize = 64 * 1024;

pub(super) struct Builder {
    tree: Tree,
    tail_bytes: u64,
    dropped: u64,
}

impl Builder {
    pub(super) fn new() -> Self {
        Self {
            tree: Tree::new(),
            tail_bytes: 0,
            dropped: 0,
        }
    }

    pub(super) fn finish(self) -> (Tree, u64) {
        (self.tree, self.dropped)
    }

    pub(super) fn add<W: FsFile>(
        &mut self,
        entry: &LayerEntry,
        data: &mut dyn Read,
        out: &mut Out<'_, W>,
    ) -> Result<(), Error> {
        let path = &entry.path[..];
        let kind = match &entry.kind {
            EntryKind::Whiteout => return self.tree.whiteout(path),
            EntryKind::Opaque => return self.tree.opaque(path),
            EntryKind::Hardlink { target } => return self.tree.link(path, target),
            EntryKind::Dir => Kind::Dir(BTreeMap::new()),
            EntryKind::Fifo => Kind::Fifo,
            EntryKind::CharDevice { major, minor } => Kind::Device {
                block: false,
                rdev: rdev(*major, *minor),
            },
            EntryKind::BlockDevice { major, minor } => Kind::Device {
                block: true,
                rdev: rdev(*major, *minor),
            },
            EntryKind::File { .. } | EntryKind::Symlink { .. } => Kind::Fifo, // replaced below, once xattrs are known
        };
        let xattrs = self.xattrs(entry);
        let kind = match &entry.kind {
            EntryKind::File { size } => self.store(false, *size, xattr_len(&xattrs), data, out)?,
            EntryKind::Symlink { target } if target.len() as u64 >= BLOCK => {
                return Err(Error::BadLayer(
                    "a symbolic link longer than a path can be".into(),
                ));
            }
            EntryKind::Symlink { target } => self.store(
                true,
                target.len() as u64,
                xattr_len(&xattrs),
                &mut &target[..],
                out,
            )?,
            _ => kind,
        };
        let meta = Meta {
            mode: entry.mode,
            uid: entry.uid,
            gid: entry.gid,
            mtime: entry.mtime,
        };
        self.tree.put(
            path,
            Node {
                meta,
                xattrs,
                kind,
                opaque: false,
                implied: false,
            },
        )
    }

    /// The entry's extended attributes in EROFS's form. overlayfs's own attributes are not taken from a layer: they
    /// would let an image steer how its layers are stacked.
    fn xattrs(&mut self, entry: &LayerEntry) -> Vec<Xattr> {
        let mut out: Vec<Xattr> = Vec::new();
        for (name, value) in &entry.xattrs {
            let kept = if name.starts_with(b"trusted.overlay.") {
                None
            } else {
                Xattr::new(name, value)
            };
            match kept {
                Some(x) => {
                    out.retain(|old| (old.prefix, &old.name) != (x.prefix, &x.name));
                    out.push(x);
                }
                None => self.dropped += 1,
            }
        }
        // the inode's count of them is 16 bits; no real file comes near
        if xattr_len(&out) > 32 * 1024 {
            self.dropped += out.len() as u64;
            out.clear();
        }
        out
    }

    /// Copies `size` bytes of contents into the image: whole blocks into the data area, and the rest either kept to
    /// sit next to the inode (if it will fit in a block with it) or in a block of its own.
    fn store<W: FsFile>(
        &mut self,
        symlink: bool,
        size: u64,
        xattrs: u64,
        data: &mut dyn Read,
        out: &mut Out<'_, W>,
    ) -> Result<Kind, Error> {
        let tail_len = size % BLOCK;
        let inline = tail_len > 0
            && INODE + xattrs + tail_len <= BLOCK
            && self.tail_bytes + tail_len <= TAIL_BUDGET;
        let on_disk = if inline { size - tail_len } else { size };
        let start = if on_disk > 0 { out.block()? } else { NO_BLOCK };
        copy(data, on_disk, |chunk| out.append(chunk))?;
        out.pad_to_block()?;
        let tail = if inline {
            let mut kept = Vec::with_capacity(tail_len as usize);
            copy(data, tail_len, |chunk| {
                kept.extend_from_slice(chunk);
                Ok(())
            })?;
            self.tail_bytes += tail_len;
            Some(kept)
        } else {
            None
        };
        Ok(Kind::Data {
            symlink,
            size,
            start,
            tail,
        })
    }
}

fn copy(
    data: &mut dyn Read,
    mut left: u64,
    mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut buf = vec![0u8; COPY.min(usize::try_from(left).unwrap_or(COPY))];
    while left > 0 {
        let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let got = data.read(buf.get_mut(..want).unwrap_or_default())?;
        if got == 0 {
            return Err(Error::BadLayer(
                "a file shorter than its header says".into(),
            ));
        }
        sink(buf.get(..got).unwrap_or_default())?;
        left -= got as u64;
    }
    Ok(())
}

/// Brings the index of directories up to date with what this layer did: its directories are in, and whatever it
/// removed or replaced, with everything under it, is out.
pub(super) fn update_index(tree: &Tree, dirs: &mut DirIndex) {
    let mut stack: Vec<(usize, Vec<u8>)> = vec![(ROOT, Vec::new())];
    while let Some((id, path)) = stack.pop() {
        let Some(node) = tree.nodes.get(id) else {
            continue;
        };
        let Kind::Dir(children) = &node.kind else {
            forget_under(dirs, &path);
            dirs.remove(&path);
            continue;
        };
        if node.opaque {
            forget_under(dirs, &path);
        }
        dirs.insert(path.clone(), node.meta);
        for (name, child) in children {
            let mut below = path.clone();
            if !below.is_empty() {
                below.push(b'/');
            }
            below.extend_from_slice(name);
            stack.push((*child, below));
        }
    }
}

/// Removes every directory strictly under `path`.
fn forget_under(dirs: &mut DirIndex, path: &[u8]) {
    if path.is_empty() {
        dirs.retain(|k, _| k.is_empty());
        return;
    }
    // every key under `path` starts with `path/`, and `0` is the byte after `/`
    let (mut from, mut to) = (path.to_vec(), path.to_vec());
    from.push(b'/');
    to.push(b'0');
    let range = (Bound::Included(from), Bound::Excluded(to));
    let gone: Vec<Vec<u8>> = dirs
        .range::<Vec<u8>, _>(range)
        .map(|(k, _)| k.clone())
        .collect();
    for key in gone {
        dirs.remove(&key);
    }
}
