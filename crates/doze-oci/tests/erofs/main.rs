//! Layers converted to EROFS images and read back by a separate, strict reader (tests/support/erofs.rs).
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod layering;
mod outside;
#[path = "../support/mod.rs"]
mod support;

use std::collections::BTreeMap;
use std::path::Path;

use doze_fs::fs::Fs;
use doze_fs::sim::SimFs;
use doze_oci::{DirIndex, ErofsSummary, Error, LayerKind, LayerLimits, write_erofs};
use support::Tar;
use support::erofs::{Image, Ino};

pub(crate) const FILE: u32 = 0o100_000;
pub(crate) const DIR: u32 = 0o040_000;
pub(crate) const CHR: u32 = 0o020_000;
pub(crate) const LNK: u32 = 0o120_000;

pub(crate) fn convert_with(
    tar: &[u8],
    dirs: &mut DirIndex,
) -> Result<(Image, ErofsSummary), Error> {
    let fs = SimFs::new();
    let path = Path::new("/layer.erofs");
    let (file, _) = fs.open_or_create(path).unwrap();
    let summary = write_erofs(tar, LayerKind::Tar, &LayerLimits::default(), &file, dirs)?;
    let bytes = fs.contents(path).unwrap();
    assert_eq!(
        fs.durable_contents(path).unwrap(),
        bytes,
        "the image is flushed"
    );
    assert_eq!(bytes.len() as u64, summary.image_bytes);
    Ok((Image(bytes), summary))
}

pub(crate) fn convert(tar: &[u8]) -> (Image, BTreeMap<String, Ino>) {
    let (image, summary) = convert_with(tar, &mut DirIndex::new()).unwrap();
    let seen = image.walk();
    assert_eq!(summary.inodes, image.inodes());
    (image, seen)
}

pub(crate) fn body(len: usize, salt: u8) -> Vec<u8> {
    (0..len).map(|i| (i % 253) as u8 ^ salt).collect()
}

#[test]
fn every_kind_of_entry_reads_back() {
    let mut t = Tar::default();
    t.dir("./");
    t.dir("usr/bin/");
    t.file("usr/bin/tool", b"#!/bin/sh\necho hi\n");
    t.raw(
        b"usr/bin/alias",
        tar::EntryType::Symlink,
        b"../../etc/anything",
        b"",
    );
    t.raw(b"usr/bin/same", tar::EntryType::Link, b"usr/bin/tool", b"");
    t.raw(b"dev/tty", tar::EntryType::Char, b"", b"");
    t.raw(b"dev/disk", tar::EntryType::Block, b"", b"");
    t.raw(b"run/pipe", tar::EntryType::Fifo, b"", b"");
    let (image, seen) = convert(&t.done());

    let tool = &seen["usr/bin/tool"];
    assert_eq!(
        (
            tool.file_type(),
            tool.perm(),
            tool.uid,
            tool.gid,
            tool.mtime
        ),
        (FILE, 0o4755, 1000, 1001, 1_700_000_000)
    );
    assert_eq!(image.data(tool), b"#!/bin/sh\necho hi\n");
    assert_eq!(tool.nlink, 2);
    assert_eq!(
        seen["usr/bin/same"].nid, tool.nid,
        "a hard link is the same inode"
    );

    let alias = &seen["usr/bin/alias"];
    assert_eq!((alias.file_type(), alias.perm()), (LNK, 0o777));
    assert_eq!(image.data(alias), b"../../etc/anything");

    assert_eq!(
        (seen["dev/tty"].file_type(), seen["dev/tty"].union),
        (CHR, 5 << 8 | 1)
    );
    assert_eq!(seen["dev/disk"].file_type(), 0o060_000);
    assert_eq!(seen["run/pipe"].file_type(), 0o010_000);
    assert_eq!(seen["usr"].file_type(), DIR);
    assert_eq!(seen["usr/bin"].perm(), 0o4755 & 0o7777);
    assert_eq!(
        seen.len(),
        11,
        "root, usr, usr/bin, dev, run and six entries"
    );
}

#[test]
fn files_of_every_size_around_a_block() {
    let sizes = [
        0usize, 1, 31, 4000, 4031, 4032, 4033, 4095, 4096, 4097, 8191, 8192, 8193, 70_000,
    ];
    let mut t = Tar::default();
    for (i, size) in sizes.iter().enumerate() {
        t.file(&format!("f{size}"), &body(*size, i as u8));
    }
    let (image, seen) = convert(&t.done());
    for (i, size) in sizes.iter().enumerate() {
        let ino = &seen[&format!("f{size}")];
        assert_eq!(ino.size, *size as u64);
        assert_eq!(image.data(ino), body(*size, i as u8), "size {size}");
        // a tail that fits beside the inode is put there; a whole number of blocks never has one
        let expect_inline = size % 4096 != 0 && 64 + size % 4096 <= 4096;
        assert_eq!(ino.layout == 2, expect_inline, "size {size}");
    }
}

#[test]
fn a_directory_of_thousands_spans_blocks_and_stays_sorted() {
    let mut t = Tar::default();
    let name = |i: usize| {
        format!(
            "big/{}-{i:05}",
            ["a", "Z", "_x", "-", "é", "long-name-padding-padding"][i % 6]
        )
    };
    for i in 0..3000 {
        t.file(&name(i), format!("{i}").as_bytes());
    }
    let (image, seen) = convert(&t.done());
    assert!(
        seen["big"].size > 8 * 4096,
        "the directory needs many blocks: {}",
        seen["big"].size
    );
    for i in (0..3000).step_by(7) {
        assert_eq!(image.data(&seen[&name(i)]), format!("{i}").as_bytes());
    }
    assert_eq!(seen.len(), 3002);
}

#[test]
fn directory_blocks_filled_to_the_last_byte() {
    // names sized so that entries land exactly on block boundaries in some of these directories
    for extra in 0..40 {
        let mut t = Tar::default();
        for i in 0..200 {
            t.file(
                &format!("d/{i:03}{}", "n".repeat(20 + (i + extra) % 37)),
                b"",
            );
        }
        let (_, seen) = convert(&t.done());
        assert_eq!(seen.len(), 202, "extra {extra}");
    }
}

#[test]
fn whiteouts_become_what_overlayfs_reads() {
    let mut t = Tar::default();
    t.file("etc/.wh.removed", b"");
    t.file("var/cache/.wh..wh..opq", b"");
    t.file("var/cache/fresh", b"new");
    t.file("opt/.wh.replaced", b"");
    t.dir("opt/replaced/");
    t.file("opt/replaced/inside", b"x");
    let (image, seen) = convert(&t.done());
    let gone = &seen["etc/removed"];
    assert_eq!(
        (gone.file_type(), gone.union, gone.perm()),
        (CHR, 0, 0),
        "a whiteout is the device 0:0"
    );
    assert_eq!(
        seen["var/cache"].xattr(4, b"overlay.opaque"),
        Some(&b"y"[..])
    );
    assert_eq!(image.data(&seen["var/cache/fresh"]), b"new");
    assert_eq!(
        seen["opt/replaced"].xattr(4, b"overlay.opaque"),
        Some(&b"y"[..]),
        "a removed, re-made directory is opaque"
    );
    assert_eq!(seen["var"].xattr(4, b"overlay.opaque"), None);
}

#[test]
fn extended_attributes_are_kept_and_overlay_ones_refused() {
    let caps = [
        1u8, 0, 0, 2, 0, 0x0a, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut t = Tar::default();
    t.pax(&[
        ("SCHILY.xattr.security.capability", &caps),
        ("SCHILY.xattr.user.note", b"hello"),
        ("SCHILY.xattr.trusted.overlay.redirect", b"/etc"),
        ("SCHILY.xattr.com.apple.thing", b"x"),
    ])
    .file("bin/ping", &body(5000, 1));
    let (image, summary) = convert_with(&t.done(), &mut DirIndex::new()).unwrap();
    let seen = image.walk();
    let ping = &seen["bin/ping"];
    assert_eq!(
        ping.xattr(6, b"capability"),
        Some(&caps[..]),
        "binary values survive, newline byte and all"
    );
    assert_eq!(ping.xattr(1, b"note"), Some(&b"hello"[..]));
    assert_eq!(ping.xattrs.len(), 2);
    assert_eq!(summary.dropped_xattrs, 2);
    assert_eq!(image.data(ping), body(5000, 1));
}

#[test]
fn large_attributes_push_the_tail_out_but_lose_nothing() {
    let big = vec![7u8; 3000];
    let mut t = Tar::default();
    for i in 0..20 {
        t.pax(&[
            ("SCHILY.xattr.user.big", &big),
            ("SCHILY.xattr.user.more", &big),
        ])
        .file(&format!("f{i}"), &body(3000, i));
    }
    let (image, seen) = convert(&t.done());
    for i in 0..20u8 {
        let ino = &seen[&format!("f{i}")];
        assert_eq!(image.data(ino), body(3000, i));
        assert_eq!(ino.xattr(1, b"big"), Some(&big[..]));
        assert_eq!(
            ino.layout, 0,
            "64 + 6000 + 3000 does not fit in a block, so the data is in a block of its own"
        );
    }
}
