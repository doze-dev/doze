//! The layer as a tree in memory: names, metadata and where each file's bytes went. File contents are not here.

use std::collections::BTreeMap;

use super::DirIndex;
use super::format::Xattr;
use crate::error::Error;

pub(super) type Id = usize;
pub(super) const ROOT: Id = 0;

/// Ownership, permissions and time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    /// Permission bits (`0o7777` at most).
    pub mode: u32,
    /// Owner.
    pub uid: u32,
    /// Group.
    pub gid: u32,
    /// Modification time, seconds since the epoch.
    pub mtime: i64,
}

impl Meta {
    /// What a directory gets when no layer says: `root:root 0755`, as Docker makes a missing parent.
    pub(super) const DEFAULT_DIR: Self = Self {
        mode: 0o755,
        uid: 0,
        gid: 0,
        mtime: 0,
    };
}

#[derive(Debug)]
pub(super) enum Kind {
    /// Children by name; a `BTreeMap` of bytes is in the order EROFS wants directory entries.
    Dir(BTreeMap<Vec<u8>, Id>),
    /// A file's contents or a symlink's target. `start` is the first data block; `tail` is the last partial block if
    /// it is to be stored next to the inode, and otherwise everything is in the blocks.
    Data {
        symlink: bool,
        size: u64,
        start: u32,
        tail: Option<Vec<u8>>,
    },
    Device {
        block: bool,
        rdev: u32,
    },
    Fifo,
    /// A name the lower layers no longer have: written as the character device 0:0 that overlayfs reads as one.
    Whiteout,
}

#[derive(Debug)]
pub(super) struct Node {
    pub meta: Meta,
    pub xattrs: Vec<Xattr>,
    pub kind: Kind,
    /// For a directory: lower layers' contents of it are hidden (an opaque marker, or a whiteout of the same name).
    pub opaque: bool,
    /// A directory this layer has no entry for (a parent of something it has, or the root): its metadata is the
    /// lower layers' for that path, filled in by [`Tree::resolve`] once they are known.
    pub implied: bool,
}

#[derive(Debug)]
pub(super) struct Tree {
    pub nodes: Vec<Node>,
}

fn implied_dir() -> Node {
    Node {
        meta: Meta::DEFAULT_DIR,
        xattrs: Vec::new(),
        kind: Kind::Dir(BTreeMap::new()),
        opaque: false,
        implied: true,
    }
}

fn split(path: &[u8]) -> (&[u8], &[u8]) {
    match path.iter().rposition(|b| *b == b'/') {
        Some(i) => (
            path.get(..i).unwrap_or_default(),
            path.get(i + 1..).unwrap_or_default(),
        ),
        None => (&[], path),
    }
}

impl Tree {
    pub(super) fn new() -> Self {
        Self {
            nodes: vec![implied_dir()],
        }
    }

    /// Gives every implied directory the metadata the lower layers gave its path (`root:root 0755` where they gave
    /// none). Nothing before this reads a directory's metadata, so the layer can be read before its lower layers'
    /// index is known (while it downloads) and the image comes out the same.
    pub(super) fn resolve(&mut self, lower: &DirIndex) {
        let mut stack: Vec<(Id, Vec<u8>)> = vec![(ROOT, Vec::new())];
        while let Some((id, path)) = stack.pop() {
            let Some(node) = self.nodes.get_mut(id) else {
                continue;
            };
            if node.implied {
                node.meta = lower.get(&path).copied().unwrap_or(Meta::DEFAULT_DIR);
                node.implied = false;
            }
            if let Kind::Dir(children) = &node.kind {
                for (name, child) in children {
                    // a hard link shares its node: a file, never a directory, so nothing is visited twice
                    let mut below = path.clone();
                    if !below.is_empty() {
                        below.push(b'/');
                    }
                    below.extend_from_slice(name);
                    stack.push((*child, below));
                }
            }
        }
    }

    fn children(&mut self, id: Id) -> Result<&mut BTreeMap<Vec<u8>, Id>, Error> {
        match self.nodes.get_mut(id).map(|n| &mut n.kind) {
            Some(Kind::Dir(children)) => Ok(children),
            _ => Err(Error::BadLayer("internal: not a directory".into())),
        }
    }

    fn child(&self, id: Id, name: &[u8]) -> Option<Id> {
        match self.nodes.get(id).map(|n| &n.kind) {
            Some(Kind::Dir(children)) => children.get(name).copied(),
            _ => None,
        }
    }

    fn is_dir(&self, id: Id) -> bool {
        matches!(self.nodes.get(id).map(|n| &n.kind), Some(Kind::Dir(_)))
    }

    fn is_whiteout(&self, id: Id) -> bool {
        matches!(self.nodes.get(id).map(|n| &n.kind), Some(Kind::Whiteout))
    }

    fn add(&mut self, node: Node) -> Id {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// The directory at `path`, made (with its parents) if this layer has not mentioned it. A made directory takes the
    /// metadata the lower layers gave that path ([`Tree::resolve`]), so that stacking this layer over them does not
    /// change it.
    pub(super) fn dir_at(&mut self, path: &[u8]) -> Result<Id, Error> {
        let mut at = ROOT;
        let mut so_far: Vec<u8> = Vec::with_capacity(path.len());
        for name in path.split(|b| *b == b'/').filter(|p| !p.is_empty()) {
            if !so_far.is_empty() {
                so_far.push(b'/');
            }
            so_far.extend_from_slice(name);
            at = match self.child(at, name) {
                Some(id) if self.is_dir(id) => id,
                found => {
                    // nothing there, or something that is not a directory and is now used as one
                    let mut made = implied_dir();
                    made.opaque = found.is_some();
                    let id = self.add(made);
                    self.children(at)?.insert(name.to_vec(), id);
                    id
                }
            };
        }
        Ok(at)
    }

    /// Puts `node` at `path`. A directory over a directory keeps the children; anything else replaces what was there.
    pub(super) fn put(&mut self, path: &[u8], mut node: Node) -> Result<(), Error> {
        if path.is_empty() {
            return self.put_root(node);
        }
        let (parent, name) = split(path);
        let parent = self.dir_at(parent)?;
        let existing = self.child(parent, name);
        match existing {
            Some(id) if self.is_dir(id) && matches!(node.kind, Kind::Dir(_)) => {
                if let Some(old) = self.nodes.get_mut(id) {
                    (old.meta, old.xattrs, old.implied) = (node.meta, node.xattrs, false);
                }
                return Ok(());
            }
            // a whiteout and then a new entry of the same name: the new one must not merge with the lower one
            Some(id) if self.is_whiteout(id) => node.opaque = true,
            _ => {}
        }
        let id = self.add(node);
        self.children(parent)?.insert(name.to_vec(), id);
        Ok(())
    }

    fn put_root(&mut self, node: Node) -> Result<(), Error> {
        match (self.nodes.get_mut(ROOT), &node.kind) {
            (Some(root), Kind::Dir(_)) => {
                (root.meta, root.xattrs, root.implied) = (node.meta, node.xattrs, false);
                Ok(())
            }
            _ => Err(Error::BadLayer(
                "the root of a layer is not a directory".into(),
            )),
        }
    }

    /// Records that the lower layers' `path` is gone.
    pub(super) fn whiteout(&mut self, path: &[u8]) -> Result<(), Error> {
        if path.is_empty() {
            return Ok(());
        }
        let (parent, name) = split(path);
        let parent = self.dir_at(parent)?;
        match self.child(parent, name) {
            // this layer already put something there: it stays, and hides what is below it
            Some(id) => {
                if let Some(node) = self.nodes.get_mut(id) {
                    node.opaque = true;
                }
            }
            None => {
                let meta = Meta {
                    mode: 0,
                    uid: 0,
                    gid: 0,
                    mtime: 0,
                };
                let id = self.add(Node {
                    meta,
                    xattrs: Vec::new(),
                    kind: Kind::Whiteout,
                    opaque: false,
                    implied: false,
                });
                self.children(parent)?.insert(name.to_vec(), id);
            }
        }
        Ok(())
    }

    /// Records that the lower layers' contents of the directory `path` are hidden.
    pub(super) fn opaque(&mut self, path: &[u8]) -> Result<(), Error> {
        let id = self.dir_at(path)?;
        if let Some(node) = self.nodes.get_mut(id) {
            node.opaque = true;
        }
        Ok(())
    }

    /// Makes `path` another name for the file at `target`, which must be earlier in this layer.
    pub(super) fn link(&mut self, path: &[u8], target: &[u8]) -> Result<(), Error> {
        let mut at = Some(ROOT);
        for name in target.split(|b| *b == b'/').filter(|p| !p.is_empty()) {
            at = at.and_then(|id| self.child(id, name));
        }
        let found = at.filter(|id| *id != ROOT && !self.is_dir(*id) && !self.is_whiteout(*id));
        let Some(id) = found else {
            let shown = String::from_utf8_lossy(target).into_owned();
            return Err(Error::BadLayer(format!(
                "a hard link to {shown:?}, which is not a file earlier in the layer"
            )));
        };
        let (parent, name) = split(path);
        if name.is_empty() {
            return Err(Error::BadLayer("a hard link in place of the root".into()));
        }
        let parent = self.dir_at(parent)?;
        self.children(parent)?.insert(name.to_vec(), id);
        Ok(())
    }
}
