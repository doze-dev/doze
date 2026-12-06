//! Where each inode goes, and writing them: the second half of a conversion, once every name is known.

use doze_fs::fs::FsFile;

use super::format::{
    self, BLOCK, Dirent, INODE, Inode, LAYOUT_INLINE, LAYOUT_PLAIN, NO_BLOCK, SLOT, SUPER_OFFSET,
    Super, Xattr,
};
use super::out::Out;
use super::tree::{Id, Kind, Node, ROOT, Tree};
use crate::error::Error;

/// A directory's entries cut into blocks.
#[derive(Debug, Default)]
struct DirPlan {
    /// The entries, sorted by name: the name and the node it leads to.
    entries: Vec<(Vec<u8>, Id)>,
    /// How many entries each block holds.
    blocks: Vec<usize>,
    /// The bytes used in the last block.
    last: u64,
    /// The first block set aside for it.
    start: u32,
    /// Whether the last block sits next to the inode.
    inline: bool,
}

/// What is decided about a node before anything is written.
#[derive(Debug, Default)]
struct Placed {
    /// Its offset in the metadata area.
    pos: u64,
    nlink: u32,
    ino: u32,
    xattrs: Vec<u8>,
    dir: Option<DirPlan>,
}

impl Placed {
    fn nid(&self) -> u64 {
        self.pos / SLOT
    }
}

/// Lays the tree out after the file data already in `out`, writes directories, inodes and the superblock, and
/// returns the number of inodes.
pub(super) fn write<W: FsFile>(tree: &Tree, out: &mut Out<'_, W>) -> Result<u64, Error> {
    let order = order(tree);
    let mut placed: Vec<Placed> = Vec::new();
    placed.resize_with(tree.nodes.len(), Placed::default);
    count_links(tree, &order, &mut placed);
    out.pad_to_block()?;
    // slot 0 is left empty, so no inode has the number 0
    let mut pos = SLOT;
    for (n, (id, parent)) in order.iter().enumerate() {
        let (Some(node), Some(p)) = (tree.nodes.get(*id), placed.get_mut(*id)) else {
            continue;
        };
        p.ino = u32::try_from(n + 1)
            .map_err(|_| Error::Unsupported("more than 4 billion inodes".into()))?;
        p.xattrs = format::xattr_body(&effective_xattrs(node));
        p.dir = plan_dir(node, *id, *parent, p.xattrs.len() as u64, out)?;
        let tail = tail_len(node, p);
        pos = fit(pos, p.xattrs.len() as u64, tail);
        p.pos = pos;
        pos += INODE + p.xattrs.len() as u64 + tail;
    }
    out.pad_to_block()?;
    let meta_start = out.pos();
    let meta_block = out.block()?;
    for (id, _) in &order {
        write_node(tree, &placed, *id, meta_start, out)?;
    }
    out.pad_to_block()?;
    let root_nid = placed.get(ROOT).map_or(0, Placed::nid);
    let sb = Super {
        root_nid: u16::try_from(root_nid)
            .map_err(|_| Error::Unsupported("internal: the root inode is too far in".into()))?,
        inodes: order.len() as u64,
        blocks: out.block()?,
        meta_block,
        build_time: 0,
    };
    out.write_at(SUPER_OFFSET, &format::superblock(&sb))?;
    Ok(order.len() as u64)
}

/// Every node once, parents before children, with the directory it was first found in.
fn order(tree: &Tree) -> Vec<(Id, Id)> {
    let mut seen = vec![false; tree.nodes.len()];
    let mut out = Vec::with_capacity(tree.nodes.len());
    let mut stack = vec![(ROOT, ROOT)];
    while let Some((id, parent)) = stack.pop() {
        match seen.get_mut(id) {
            Some(s) if !*s => *s = true,
            _ => continue,
        }
        out.push((id, parent));
        if let Some(Kind::Dir(children)) = tree.nodes.get(id).map(|n| &n.kind) {
            stack.extend(children.values().rev().map(|child| (*child, id)));
        }
    }
    out
}

/// A directory has two links and one for each directory in it; anything else has one for each name it has.
fn count_links(tree: &Tree, order: &[(Id, Id)], placed: &mut [Placed]) {
    for (id, _) in order {
        let Some(Kind::Dir(children)) = tree.nodes.get(*id).map(|n| &n.kind) else {
            continue;
        };
        let mut subdirs = 0;
        for child in children.values() {
            let is_dir = matches!(tree.nodes.get(*child).map(|n| &n.kind), Some(Kind::Dir(_)));
            match (is_dir, placed.get_mut(*child)) {
                (true, _) => subdirs += 1,
                (false, Some(p)) => p.nlink += 1,
                (false, None) => {}
            }
        }
        if let Some(p) = placed.get_mut(*id) {
            p.nlink = 2 + subdirs;
        }
    }
}

/// A directory marked opaque says so to overlayfs with an attribute.
fn effective_xattrs(node: &Node) -> Vec<Xattr> {
    let mut xattrs = node.xattrs.clone();
    if node.opaque && matches!(node.kind, Kind::Dir(_)) {
        xattrs.extend(Xattr::new(b"trusted.overlay.opaque", b"y"));
    }
    xattrs
}

/// Cuts a directory's entries into blocks and sets aside the blocks that will not sit next to the inode.
fn plan_dir<W: FsFile>(
    node: &Node,
    id: Id,
    parent: Id,
    xattrs: u64,
    out: &mut Out<'_, W>,
) -> Result<Option<DirPlan>, Error> {
    let Kind::Dir(children) = &node.kind else {
        return Ok(None);
    };
    let mut entries: Vec<(Vec<u8>, Id)> = children
        .iter()
        .map(|(name, child)| (name.clone(), *child))
        .collect();
    entries.push((b".".to_vec(), id));
    entries.push((b"..".to_vec(), parent));
    entries.sort();
    let mut blocks = Vec::new();
    let (mut count, mut used) = (0usize, 0u64);
    for (name, _) in &entries {
        let need = format::dirents_len(std::iter::once(&name[..]));
        if used + need > BLOCK {
            blocks.push(count);
            (count, used) = (0, 0);
        }
        count += 1;
        used += need;
    }
    blocks.push(count);
    let inline = used < BLOCK && INODE + xattrs + used <= BLOCK;
    let whole = blocks.len() as u64 - u64::from(inline);
    let start = if whole > 0 {
        out.reserve(whole)?
    } else {
        NO_BLOCK
    };
    Ok(Some(DirPlan {
        entries,
        blocks,
        last: used,
        start,
        inline,
    }))
}

/// The bytes that follow the inode and its attributes.
fn tail_len(node: &Node, placed: &Placed) -> u64 {
    match (&node.kind, &placed.dir) {
        (
            Kind::Data {
                tail: Some(tail), ..
            },
            _,
        ) => tail.len() as u64,
        (_, Some(dir)) if dir.inline => dir.last,
        _ => 0,
    }
}

/// The first position at or after `pos` where an inode with `xattrs` bytes of attributes and `tail` bytes of inline
/// data may start: on a slot, with the inode itself in one block and the tail in one block.
fn fit(pos: u64, xattrs: u64, tail: u64) -> u64 {
    let pos = pos.next_multiple_of(SLOT);
    let next_block = pos.next_multiple_of(BLOCK);
    if pos % BLOCK + INODE > BLOCK || (pos + INODE + xattrs) % BLOCK + tail > BLOCK {
        next_block
    } else {
        pos
    }
}

fn mode_of(node: &Node) -> u32 {
    let kind = match &node.kind {
        Kind::Dir(_) => format::S_IFDIR,
        Kind::Data { symlink: true, .. } => return format::S_IFLNK | 0o777,
        Kind::Data { .. } => format::S_IFREG,
        Kind::Device { block: true, .. } => format::S_IFBLK,
        Kind::Device { block: false, .. } => format::S_IFCHR,
        Kind::Fifo => format::S_IFIFO,
        Kind::Whiteout => return format::S_IFCHR,
    };
    kind | (node.meta.mode & 0o7777)
}

fn write_node<W: FsFile>(
    tree: &Tree,
    placed: &[Placed],
    id: Id,
    meta_start: u64,
    out: &mut Out<'_, W>,
) -> Result<(), Error> {
    let (Some(node), Some(p)) = (tree.nodes.get(id), placed.get(id)) else {
        return Ok(());
    };
    let (layout, size, union, tail) = match (&node.kind, &p.dir) {
        (
            Kind::Data {
                size, start, tail, ..
            },
            _,
        ) => {
            let layout = if tail.is_some() {
                LAYOUT_INLINE
            } else {
                LAYOUT_PLAIN
            };
            (layout, *size, *start, tail.clone().unwrap_or_default())
        }
        (Kind::Dir(_), Some(dir)) => {
            let tail = write_dir(tree, placed, dir, out)?;
            let size = (dir.blocks.len() as u64 - 1) * BLOCK + dir.last;
            (
                if dir.inline {
                    LAYOUT_INLINE
                } else {
                    LAYOUT_PLAIN
                },
                size,
                dir.start,
                tail,
            )
        }
        (Kind::Device { rdev, .. }, _) => (LAYOUT_PLAIN, 0, *rdev, Vec::new()),
        _ => (LAYOUT_PLAIN, 0, 0, Vec::new()),
    };
    let inode = Inode {
        layout,
        xattr_count: format::xattr_count(p.xattrs.len() as u64).unwrap_or(0),
        mode: mode_of(node),
        size,
        union,
        ino: p.ino,
        uid: node.meta.uid,
        gid: node.meta.gid,
        mtime: u64::try_from(node.meta.mtime).unwrap_or(0),
        nlink: p.nlink.max(1),
    };
    out.pad_to(meta_start + p.pos)?;
    out.append(&format::inode(&inode))?;
    out.append(&p.xattrs)?;
    out.append(&tail)
}

/// Writes a directory's whole blocks into the place set aside for them and returns the block that goes next to the
/// inode (empty if none does).
fn write_dir<W: FsFile>(
    tree: &Tree,
    placed: &[Placed],
    dir: &DirPlan,
    out: &mut Out<'_, W>,
) -> Result<Vec<u8>, Error> {
    let mut rest = &dir.entries[..];
    let mut tail = Vec::new();
    for (n, count) in dir.blocks.iter().enumerate() {
        let (here, after) = rest.split_at((*count).min(rest.len()));
        rest = after;
        let dirents: Vec<Dirent<'_>> = here
            .iter()
            .map(|(name, id)| Dirent {
                name,
                nid: placed.get(*id).map_or(0, Placed::nid),
                kind: tree
                    .nodes
                    .get(*id)
                    .map_or(0, |node| format::dirent_type(mode_of(node))),
            })
            .collect();
        let mut block = format::dir_block(&dirents);
        if dir.inline && n + 1 == dir.blocks.len() {
            tail = block;
        } else {
            block.resize(BLOCK as usize, 0);
            out.write_at((u64::from(dir.start) + n as u64) * BLOCK, &block)?;
        }
    }
    Ok(tail)
}
