//! Layers as builders make them, and as an attacker would.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::io::Write;

mod support;
use support::Tar;

use doze_oci::{Digest, EntryKind, Error, LayerEntry, LayerKind, LayerLimits, read_layer};

type Seen = Vec<(LayerEntry, Vec<u8>)>;

fn read(bytes: &[u8], kind: LayerKind) -> Result<(Seen, doze_oci::LayerSummary), Error> {
    let mut seen = Vec::new();
    let summary = read_layer(bytes, kind, &LayerLimits::default(), |entry, data| {
        let mut body = Vec::new();
        data.read_to_end(&mut body)?;
        seen.push((entry.clone(), body));
        Ok(())
    })?;
    Ok((seen, summary))
}

fn paths(bytes: &[u8]) -> Vec<String> {
    let (seen, _) = read(bytes, LayerKind::Tar).unwrap();
    seen.iter()
        .map(|(e, _)| String::from_utf8(e.path.clone()).unwrap())
        .collect()
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(bytes).unwrap();
    enc.finish().unwrap()
}

fn zstd(bytes: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
}

fn sample() -> Vec<u8> {
    let mut t = Tar::default();
    t.dir("./");
    t.dir("./usr/");
    t.dir("usr/bin/");
    t.file("usr/bin/tool", b"#!/bin/sh\necho hi\n");
    t.raw(
        b"usr/bin/alias",
        tar::EntryType::Symlink,
        b"../../etc/anything",
        b"",
    );
    t.raw(
        b"usr/bin/same",
        tar::EntryType::Link,
        b"./usr/bin/tool",
        b"",
    );
    t.raw(b"dev/tty", tar::EntryType::Char, b"", b"");
    t.raw(b"run/pipe", tar::EntryType::Fifo, b"", b"");
    t.file("/etc/abs", b"x");
    t.done()
}

#[test]
fn entries_come_out_checked_and_in_order() {
    let tar = sample();
    let (seen, summary) = read(&tar, LayerKind::Tar).unwrap();
    let kinds: Vec<_> = seen
        .iter()
        .map(|(e, _)| {
            (
                String::from_utf8_lossy(&e.path).into_owned(),
                e.kind.clone(),
            )
        })
        .collect();
    assert_eq!(kinds[0], (String::new(), EntryKind::Dir));
    assert_eq!(kinds[2], ("usr/bin".into(), EntryKind::Dir));
    assert_eq!(
        kinds[3],
        ("usr/bin/tool".into(), EntryKind::File { size: 18 })
    );
    assert_eq!(
        kinds[4].1,
        EntryKind::Symlink {
            target: b"../../etc/anything".to_vec()
        }
    );
    assert_eq!(
        kinds[5].1,
        EntryKind::Hardlink {
            target: b"usr/bin/tool".to_vec()
        }
    );
    assert_eq!(kinds[6].1, EntryKind::CharDevice { major: 5, minor: 1 });
    assert_eq!(kinds[7].1, EntryKind::Fifo);
    assert_eq!(kinds[8].0, "etc/abs");
    assert_eq!(seen[3].1, b"#!/bin/sh\necho hi\n");
    let tool = &seen[3].0;
    assert_eq!(
        (tool.mode, tool.uid, tool.gid, tool.mtime),
        (0o4755, 1000, 1001, 1_700_000_000)
    );
    assert_eq!((summary.entries, summary.skipped), (9, 0));
    assert_eq!(summary.diff_id, Digest::of(&tar));
    assert_eq!(summary.uncompressed_bytes, tar.len() as u64);
}

#[test]
fn every_packing_gives_the_same_entries_and_diff_id() {
    let tar = sample();
    let plain = read(&tar, LayerKind::Tar).unwrap();
    assert_eq!(read(&gzip(&tar), LayerKind::TarGzip).unwrap(), plain);
    assert_eq!(read(&zstd(&tar), LayerKind::TarZstd).unwrap(), plain);
}

#[test]
fn a_gzip_of_several_members_is_one_layer() {
    let tar = sample();
    let (a, b) = tar.split_at(700);
    let joined = [gzip(a), gzip(b)].concat();
    assert_eq!(
        read(&joined, LayerKind::TarGzip).unwrap().1.diff_id,
        Digest::of(&tar)
    );
}

#[test]
fn zstd_frames_and_skippable_frames() {
    let tar = sample();
    let (a, b) = tar.split_at(1000);
    let mut joined = Vec::new();
    joined.extend_from_slice(&[0x50, 0x2A, 0x4D, 0x18, 3, 0, 0, 0, 9, 9, 9]);
    joined.extend_from_slice(&zstd(a));
    joined.extend_from_slice(&[0x5F, 0x2A, 0x4D, 0x18, 0, 0, 0, 0]);
    joined.extend_from_slice(&zstd(b));
    joined.extend_from_slice(&[0x51, 0x2A, 0x4D, 0x18, 2, 0, 0, 0, 1, 2]);
    assert_eq!(
        read(&joined, LayerKind::TarZstd).unwrap().1.diff_id,
        Digest::of(&tar)
    );

    let cut = &joined[..joined.len() - 1];
    assert!(read(cut, LayerKind::TarZstd).is_err());
}

#[test]
fn whiteouts_are_recognised() {
    let mut t = Tar::default();
    t.file("etc/.wh.removed", b"");
    t.file("var/cache/.wh..wh..opq", b"");
    t.file(".wh..wh.plnk/123", b"");
    t.file(".wh..wh.aufs", b"");
    t.file("keep", b"k");
    let (seen, summary) = read(&t.done(), LayerKind::Tar).unwrap();
    assert_eq!(
        (seen[0].0.path.as_slice(), &seen[0].0.kind),
        (&b"etc/removed"[..], &EntryKind::Whiteout)
    );
    assert_eq!(
        (seen[1].0.path.as_slice(), &seen[1].0.kind),
        (&b"var/cache"[..], &EntryKind::Opaque)
    );
    assert_eq!(
        summary.skipped, 1,
        "the aufs marker file; the plnk directory entry is an ordinary path"
    );
    assert_eq!(seen.last().unwrap().0.path, b"keep");
}

#[test]
fn a_path_cannot_leave_the_image() {
    for hostile in ["../outside", "a/../../outside", "..", "ok/.."] {
        let mut t = Tar::default();
        t.file(hostile, b"x");
        assert!(
            matches!(read(&t.done(), LayerKind::Tar), Err(Error::BadLayer(_))),
            "{hostile}"
        );
    }
    let mut t = Tar::default();
    t.raw(b"link", tar::EntryType::Link, b"../../etc/shadow", b"");
    assert!(matches!(
        read(&t.done(), LayerKind::Tar),
        Err(Error::BadLayer(_))
    ));

    let mut t = Tar::default();
    t.pax(&[("path", b"deep/../../../outside")])
        .file("placeholder", b"x");
    assert!(
        matches!(read(&t.done(), LayerKind::Tar), Err(Error::BadLayer(_))),
        "a PAX path is checked too"
    );
}

#[test]
fn absolute_paths_and_links_are_made_relative() {
    let mut t = Tar::default();
    t.file("/etc/passwd", b"x");
    t.raw(b"/bin/sh", tar::EntryType::Link, b"/bin/busybox", b"");
    let (seen, _) = read(&t.done(), LayerKind::Tar).unwrap();
    assert_eq!(seen[0].0.path, b"etc/passwd");
    assert_eq!(
        seen[1].0.kind,
        EntryKind::Hardlink {
            target: b"bin/busybox".to_vec()
        }
    );
}

#[test]
fn pax_records_override_the_header() {
    let long = format!("{}/file", "d".repeat(150));
    let mut t = Tar::default();
    t.pax(&[
        ("path", long.as_bytes()),
        ("uid", b"70000000"),
        ("gid", b"70000001"),
        ("mtime", b"1800000000.123456789"),
        ("SCHILY.xattr.security.capability", &[1, 0, 0, 2, 0, 4]),
        ("SCHILY.xattr.user.note", b"hello=world\nline2"),
    ])
    .file("short", b"body");
    let (seen, _) = read(&t.done(), LayerKind::Tar).unwrap();
    let (e, body) = &seen[0];
    assert_eq!(e.path, long.as_bytes());
    assert_eq!(
        (e.uid, e.gid, e.mtime),
        (70_000_000, 70_000_001, 1_800_000_000)
    );
    assert_eq!(
        e.xattrs[0],
        (b"security.capability".to_vec(), vec![1, 0, 0, 2, 0, 4])
    );
    assert_eq!(
        e.xattrs[1],
        (b"user.note".to_vec(), b"hello=world\nline2".to_vec())
    );
    assert_eq!(body, b"body");
}

#[test]
fn non_utf8_names_pass_through() {
    let mut t = Tar::default();
    t.raw(b"caf\xe9/na\xefve", tar::EntryType::Regular, b"", b"x");
    let (seen, _) = read(&t.done(), LayerKind::Tar).unwrap();
    assert_eq!(seen[0].0.path, b"caf\xe9/na\xefve");
}

#[test]
fn limits_hold() {
    let mut t = Tar::default();
    for i in 0..10 {
        t.file(&format!("f{i}"), &[7; 2000]);
    }
    let tar = t.done();
    let few = LayerLimits {
        max_entries: 5,
        ..LayerLimits::default()
    };
    assert!(matches!(
        read_layer(&tar[..], LayerKind::Tar, &few, |_, _| Ok(())),
        Err(Error::BadLayer(_))
    ));

    let small = LayerLimits {
        max_bytes: 4096,
        ..LayerLimits::default()
    };
    let got = read_layer(&tar[..], LayerKind::Tar, &small, |_, _| Ok(()));
    assert!(matches!(got, Err(Error::TooLarge { what: "layer", .. })));

    let mut t = Tar::default();
    t.pax(&[("SCHILY.xattr.user.big", &[1; 5000])])
        .file("f", b"");
    let tight = LayerLimits {
        max_xattr_bytes: 1000,
        ..LayerLimits::default()
    };
    assert!(matches!(
        read_layer(&t.done()[..], LayerKind::Tar, &tight, |_, _| Ok(())),
        Err(Error::BadLayer(_))
    ));
}

/// 200 MB of zeros in 200 KB of gzip: the limit stops it long before it is all inflated.
#[test]
fn a_decompression_bomb_is_stopped() {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let block = vec![0u8; 1 << 20];
    for _ in 0..200 {
        enc.write_all(&block).unwrap();
    }
    let bomb = enc.finish().unwrap();
    assert!(bomb.len() < 400_000);
    let limits = LayerLimits {
        max_bytes: 8 << 20,
        ..LayerLimits::default()
    };
    let got = read_layer(&bomb[..], LayerKind::TarGzip, &limits, |_, _| Ok(()));
    assert!(matches!(got, Err(Error::TooLarge { len, .. }) if len < 16 << 20));
}

#[test]
fn the_diff_id_covers_bytes_after_the_end_marker() {
    let mut tar = sample();
    tar.extend_from_slice(&[0; 4096]);
    assert_eq!(
        read(&tar, LayerKind::Tar).unwrap().1.diff_id,
        Digest::of(&tar)
    );
}

#[test]
fn damage_is_an_error_not_a_panic() {
    let tar = sample();
    assert!(
        read(&tar[..700], LayerKind::Tar).is_err(),
        "cut inside an entry"
    );
    assert!(read(b"not gzip at all", LayerKind::TarGzip).is_err());
    assert!(read(b"not zstd at all", LayerKind::TarZstd).is_err());
    let gz = gzip(&tar);
    assert!(read(&gz[..gz.len() / 2], LayerKind::TarGzip).is_err());
    let mut flipped = tar.clone();
    flipped[100] ^= 0xff;
    assert!(
        read(&flipped, LayerKind::Tar).is_err(),
        "a header whose checksum is wrong"
    );
}

#[test]
fn a_visitor_error_stops_the_read() {
    let got = read_layer(
        &sample()[..],
        LayerKind::Tar,
        &LayerLimits::default(),
        |e, _| {
            if e.path == b"usr/bin/tool" {
                Err(Error::Unsupported("stop here".into()))
            } else {
                Ok(())
            }
        },
    );
    assert!(matches!(got, Err(Error::Unsupported(_))));
}

#[test]
fn an_unread_file_body_is_still_hashed() {
    let tar = sample();
    let summary = read_layer(&tar[..], LayerKind::Tar, &LayerLimits::default(), |_, _| {
        Ok(())
    })
    .unwrap();
    assert_eq!(summary.diff_id, Digest::of(&tar));
    assert_eq!(paths(&tar).len(), 9);
}

#[test]
fn gnu_long_names_and_binary_numbers() {
    let long = format!("{}/leaf", "g".repeat(200));
    let target = format!("{}/target", "t".repeat(180));
    let mut t = Tar::default();
    t.raw(
        b"././@LongLink",
        tar::EntryType::GNULongLink,
        b"",
        format!("{target}\0").as_bytes(),
    );
    t.raw(
        b"././@LongLink",
        tar::EntryType::GNULongName,
        b"",
        format!("{long}\0").as_bytes(),
    );
    t.raw(b"short", tar::EntryType::Symlink, b"short-target", b"");
    // a uid too large for seven octal digits, stored as GNU tar stores it: a big-endian binary number
    let at = t.0.len();
    t.file("big-owner", b"");
    t.0[at + 108..at + 116].copy_from_slice(&[0x80, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff]);
    let mut header = tar::Header::from_byte_slice(&t.0[at..at + 512]).clone();
    header.set_cksum();
    t.0[at..at + 512].copy_from_slice(header.as_bytes());
    let (seen, _) = read(&t.done(), LayerKind::Tar).unwrap();
    assert_eq!(seen[0].0.path, long.as_bytes());
    assert_eq!(
        seen[0].0.kind,
        EntryKind::Symlink {
            target: target.into_bytes()
        }
    );
    assert_eq!(seen[1].0.uid, 0x7fff_ffff);
}

#[test]
fn a_ustar_prefix_is_joined() {
    let mut t = Tar::default();
    let at = t.0.len();
    t.file("leaf", b"x");
    t.0[at + 345..at + 351].copy_from_slice(b"a/deep");
    let mut header = tar::Header::from_byte_slice(&t.0[at..at + 512]).clone();
    header.set_cksum();
    t.0[at..at + 512].copy_from_slice(header.as_bytes());
    assert_eq!(paths(&t.done()), ["a/deep/leaf"]);
}

#[test]
fn a_link_with_a_size_has_no_body() {
    let mut t = Tar::default();
    let at = t.0.len();
    t.raw(b"l", tar::EntryType::Symlink, b"target", b"");
    let mut header = tar::Header::from_byte_slice(&t.0[at..at + 512]).clone();
    header.set_size(4096);
    header.set_cksum();
    t.0[at..at + 512].copy_from_slice(header.as_bytes());
    t.file("after", b"y");
    assert_eq!(paths(&t.done()), ["l", "after"]);
}

#[test]
fn sparse_files_are_refused_not_misread() {
    let mut t = Tar::default();
    t.pax(&[("GNU.sparse.major", b"1")]).file("s", b"x");
    assert!(matches!(
        read(&t.done(), LayerKind::Tar),
        Err(Error::BadLayer(_))
    ));
}
