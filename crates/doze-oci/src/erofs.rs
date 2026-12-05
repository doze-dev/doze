//! A layer as an EROFS image: the read-only file system the guest mounts, one image per layer, stacked with overlayfs.
//!
//! The layer's tar is read once, front to back. File contents go straight into the image as they arrive; names and
//! metadata are kept in memory and written after, so memory grows with the number of files and not with their size.
//! Whiteouts become what overlayfs reads as whiteouts (a character device 0:0, and `trusted.overlay.opaque` on a
//! directory), so a stack of these images mounted as overlay lower layers shows the image exactly.
//!
//! The same layer always gives the same bytes: nothing of the time or the machine goes into the image.

mod build;
mod format;
mod out;
mod place;
mod tree;

use std::collections::BTreeMap;
use std::io::Read;

use doze_fs::fs::FsFile;

use crate::error::Error;
use crate::layer::{LayerLimits, LayerSummary, read_layer};
use crate::manifest::LayerKind;

pub use tree::Meta;

/// The directories of the layers below, by path, with their ownership and permissions.
///
/// A layer may put a file in `usr/lib` without an entry for `usr` or `usr/lib`: they are in a lower layer. The image
/// still needs those directories, and overlayfs shows the top-most layer's version of a directory, so they must be
/// written with the metadata the lower layers gave them. Pass the same index to each layer of an image, lowest first;
/// each conversion reads it and brings it up to date.
pub type DirIndex = BTreeMap<Vec<u8>, Meta>;

/// What converting one layer made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErofsSummary {
    /// What reading the layer found, with its diff id.
    pub layer: LayerSummary,
    /// The size of the image.
    pub image_bytes: u64,
    /// How many inodes it holds.
    pub inodes: u64,
    /// Extended attributes left out: in a namespace EROFS cannot store, too long, or overlayfs's own.
    pub dropped_xattrs: u64,
}

/// Converts the layer read from `layer` into an EROFS image written to `image`, which is emptied first and flushed
/// to disk at the end.
///
/// # Errors
/// Anything [`read_layer`] refuses, a hard link to something that is not an earlier file of the layer, or the disk
/// refusing. On an error the image is unfinished and must not be used.
pub fn write_erofs<R: Read, W: FsFile>(
    layer: R,
    kind: LayerKind,
    limits: &LayerLimits,
    image: &W,
    dirs: &mut DirIndex,
) -> Result<ErofsSummary, Error> {
    read_erofs(layer, kind, limits, image)?.finish(dirs)
}

/// The first part of [`write_erofs`], which needs nothing of the layers below: the layer is read whole, its file
/// contents are in `image`, and its tree waits in memory for the lower layers' directories ([`ReadErofs::finish`]).
/// What lets a layer be converted while it downloads, before the layers under it are converted.
///
/// # Errors
/// As [`write_erofs`].
pub fn read_erofs<'w, R: Read, W: FsFile>(
    layer: R,
    kind: LayerKind,
    limits: &LayerLimits,
    image: &'w W,
) -> Result<ReadErofs<'w, W>, Error> {
    image.set_len(0)?;
    let mut out = out::Out::new(image);
    let mut builder = build::Builder::new();
    let summary = read_layer(layer, kind, limits, |entry, data| {
        builder.add(entry, data, &mut out)
    })?;
    let (tree, dropped_xattrs) = builder.finish();
    Ok(ReadErofs {
        out,
        tree,
        summary,
        dropped_xattrs,
    })
}

/// A layer read by [`read_erofs`]: its contents written, its names and metadata not yet.
pub struct ReadErofs<'w, W: FsFile> {
    out: out::Out<'w, W>,
    tree: tree::Tree,
    summary: LayerSummary,
    dropped_xattrs: u64,
}

impl<W: FsFile> std::fmt::Debug for ReadErofs<'_, W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadErofs")
            .field("layer", &self.summary)
            .field("nodes", &self.tree.nodes.len())
            .finish_non_exhaustive()
    }
}

impl<W: FsFile> ReadErofs<'_, W> {
    /// What reading the layer found (its diff id among it).
    #[must_use]
    pub fn layer(&self) -> &LayerSummary {
        &self.summary
    }

    /// Writes the rest of the image over the lower layers' directories `dirs` (the directories this layer
    /// implies take their metadata from there), flushes it, and brings `dirs` up to date with this layer.
    ///
    /// # Errors
    /// The disk refusing; the image is then unfinished and must not be used.
    pub fn finish(self, dirs: &mut DirIndex) -> Result<ErofsSummary, Error> {
        let Self {
            mut out,
            mut tree,
            summary,
            dropped_xattrs,
        } = self;
        tree.resolve(dirs);
        let inodes = place::write(&tree, &mut out)?;
        let image_bytes = out.finish()?;
        build::update_index(&tree, dirs);
        Ok(ErofsSummary {
            layer: summary,
            image_bytes,
            inodes,
            dropped_xattrs,
        })
    }
}
