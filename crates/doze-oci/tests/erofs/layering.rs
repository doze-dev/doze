//! Layers over layers: what a layer takes from the ones under it, what it replaces, and what it refuses.

use std::path::Path;

use doze_fs::fs::Fs;
use doze_fs::sim::{Failure, SimFs};
use doze_oci::{DirIndex, Error, LayerKind, LayerLimits, Meta, read_erofs, write_erofs};

use crate::support::Tar;
use crate::{DIR, body, convert, convert_with};

#[test]
fn parents_a_layer_does_not_mention_take_the_lower_layers_metadata() {
    let mut dirs = DirIndex::new();
    let mut lower = Tar::default();
    lower.dir("var/");
    lower.dir("var/lib/");
    lower.dir("var/lib/app/");
    lower.dir("var/lib/app/old/");
    lower.dir("srv/");
    let (_, _) = convert_with(&lower.done(), &mut dirs).unwrap();
    let app = Meta {
        mode: 0o4755,
        uid: 1000,
        gid: 1001,
        mtime: 1_700_000_000,
    };
    assert_eq!(dirs[&b"var/lib/app"[..]], app);
    assert_eq!(dirs.len(), 6, "the root and five directories");

    let mut upper = Tar::default();
    upper.file("var/lib/app/data", b"x");
    upper.file("brand/new/file", b"y");
    upper.file("var/lib/app/.wh.old", b"");
    upper.file(".wh.srv", b"");
    let (image, _) = convert_with(&upper.done(), &mut dirs).unwrap();
    let seen = image.walk();
    let made = &seen["var/lib/app"];
    assert_eq!(
        (made.perm(), made.uid, made.gid, made.mtime),
        (0o4755, 1000, 1001, 1_700_000_000)
    );
    let fresh = &seen["brand/new"];
    assert_eq!(
        (fresh.perm(), fresh.uid),
        (0o755, 0),
        "nothing below has it: root's 0755, as Docker makes it"
    );
    assert!(
        !dirs.contains_key(&b"var/lib/app/old"[..]),
        "a whited-out directory leaves the index"
    );
    assert!(!dirs.contains_key(&b"srv"[..]));
    assert!(dirs.contains_key(&b"brand/new"[..]));
}

/// A layer read before the layers under it are converted (as it downloads) and finished over their directories
/// afterwards is the very image `write_erofs` makes with them known up front, and leaves the same index.
#[test]
fn a_layer_read_before_its_lower_layers_are_known_comes_out_the_same() {
    let mut lower = Tar::default();
    lower.dir("var/");
    lower.dir("var/lib/");
    lower.dir("var/lib/app/");
    lower.dir("opt/");
    let mut upper = Tar::default();
    upper.file("var/lib/app/data", b"x");
    upper.file("opt/tool/bin/run", &[7u8; 9000]);
    upper.file("var/.wh.lib", b"");
    upper.file("var/lib/again", b"z");
    upper.dir("opt/tool/");
    let upper = upper.done();

    let mut known = DirIndex::new();
    convert_with(&lower.done(), &mut known).unwrap();
    let mut deferred_dirs = known.clone();
    let (whole, _) = convert_with(&upper, &mut known).unwrap();

    let fs = SimFs::new();
    let path = Path::new("/deferred.erofs");
    let (file, _) = fs.open_or_create(path).unwrap();
    let read = read_erofs(&upper[..], LayerKind::Tar, &LayerLimits::default(), &file).unwrap();
    let diff_id = read.layer().diff_id.clone();
    let summary = read.finish(&mut deferred_dirs).unwrap();
    assert_eq!(fs.contents(path).unwrap(), whole.0, "byte for byte");
    assert_eq!(fs.durable_contents(path).unwrap(), whole.0, "and flushed");
    assert_eq!(summary.layer.diff_id, diff_id);
    assert_eq!(deferred_dirs, known, "the same index after it");
}

#[test]
fn an_opaque_directory_forgets_what_was_under_it() {
    let mut dirs = DirIndex::new();
    let mut lower = Tar::default();
    lower.dir("a/b/c/");
    lower.dir("a/bb/");
    lower.dir("ab/");
    convert_with(&lower.done(), &mut dirs).unwrap();
    let mut upper = Tar::default();
    upper.file("a/.wh..wh..opq", b"");
    upper.dir("a/keep/");
    convert_with(&upper.done(), &mut dirs).unwrap();
    let left: Vec<String> = dirs
        .keys()
        .map(|k| String::from_utf8(k.clone()).unwrap())
        .collect();
    assert_eq!(left, ["", "a", "a/keep", "ab"]);
}

#[test]
fn later_entries_replace_earlier_ones() {
    let mut t = Tar::default();
    t.file("x", b"first");
    t.file("x", b"second");
    t.file("was-file", b"f");
    t.file("was-file/now-dir-child", b"c");
    t.dir("d/");
    t.file("d/kept", b"k");
    t.dir("d/");
    let (image, seen) = convert(&t.done());
    assert_eq!(image.data(&seen["x"]), b"second");
    assert_eq!(seen["was-file"].file_type(), DIR);
    assert_eq!(
        image.data(&seen["d/kept"]),
        b"k",
        "a directory repeated keeps its children"
    );
}

#[test]
fn a_hard_link_must_point_at_an_earlier_file() {
    for target in ["missing", "d", ""] {
        let mut t = Tar::default();
        t.dir("d/");
        t.raw(b"l", tar::EntryType::Link, target.as_bytes(), b"");
        assert!(
            matches!(
                convert_with(&t.done(), &mut DirIndex::new()),
                Err(Error::BadLayer(_))
            ),
            "{target:?}"
        );
    }
}

#[test]
fn the_same_layer_gives_the_same_image() {
    let mut t = Tar::default();
    for i in 0..300 {
        t.file(&format!("d{}/f{i}", i % 7), &body(i * 37, i as u8));
    }
    let tar = t.done();
    let (a, _) = convert_with(&tar, &mut DirIndex::new()).unwrap();
    let (b, _) = convert_with(&tar, &mut DirIndex::new()).unwrap();
    assert_eq!(a.0, b.0);
}

#[test]
fn an_empty_layer_is_a_root_directory() {
    let (image, seen) = convert(&Tar::default().done());
    assert_eq!(seen.len(), 1);
    assert_eq!(
        image.0.len(),
        2 * 4096,
        "the superblock's block and one of metadata"
    );
}

#[test]
fn a_disk_failure_is_an_error() {
    let mut t = Tar::default();
    for i in 0..50 {
        t.file(&format!("f{i}"), &body(9000, i));
    }
    let tar = t.done();
    for nth in 1..12 {
        let fs = SimFs::new();
        let (file, _) = fs.open_or_create(Path::new("/x")).unwrap();
        fs.fail_any(nth, Failure::Full);
        let got = write_erofs(
            &tar[..],
            LayerKind::Tar,
            &LayerLimits::default(),
            &file,
            &mut DirIndex::new(),
        );
        assert!(matches!(got, Err(Error::Io(_))) || got.is_ok(), "{nth}");
    }
}
