#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::manifest::FORMAT;
use crate::note::{Held, Note};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let home = std::env::temp_dir().join(format!("dz-shelf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Home(home)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One of the project in `project`, finished.
fn one(w: Written, project: &str) -> PathBuf {
    let at = w.path().to_owned();
    let manifest = Manifest {
        format: FORMAT,
        folder: Manifest::word_of(Path::new(project)),
        ..Manifest::default()
    };
    w.finish(&manifest).unwrap();
    at
}

fn names(all: Vec<Found>) -> Vec<String> {
    let name = |f: Found| f.path.file_stem().unwrap().to_string_lossy().into_owned();
    all.into_iter().map(name).collect()
}

#[test]
fn the_newest_is_first_and_every_way_back_is_kept() {
    let home = Home::new("newest");
    let (home, me) = (&home.0, Path::new("/me"));
    let dir = made(home, "shop").unwrap();
    assert!(all(home, "other").unwrap().is_empty());
    for stamp in ["2026-01-02-000000", "2026-01-01-000000"] {
        one(begin(&dir, "", stamp).unwrap(), "/me");
    }
    let old = one(begin(&dir, BEFORE, "2026-01-01-120000").unwrap(), "/me");
    let its = one(begin(&dir, BEFORE, "2026-01-01-130000").unwrap(), "/other");
    let new = one(begin(&dir, BEFORE, "2026-01-03-000000").unwrap(), "/me");
    std::fs::write(dir.join("x.tar.part"), "").unwrap();
    assert_eq!(
        names(all(home, "shop").unwrap()),
        [
            "before-restore-2026-01-03-000000",
            "2026-01-02-000000",
            "before-restore-2026-01-01-130000",
            "before-restore-2026-01-01-120000",
            "2026-01-01-000000",
        ]
    );
    assert!(old.exists() && new.exists() && its.exists());
    let (files, bytes) = replaced(&all(home, "shop").unwrap(), me);
    let len = |p: &Path| p.metadata().unwrap().len();
    assert_eq!((files, bytes), (2, len(&old) + len(&new)));
}

/// Two of one second have two names, and the second is the newer.
#[test]
fn a_name_is_reserved_before_the_first_byte() {
    let home = Home::new("names");
    let dir = made(&home.0, "shop").unwrap();
    let mut open: Vec<Written> = Vec::new();
    for _ in 0..11 {
        open.push(begin(&dir, "", "2026-01-01-000000").unwrap());
    }
    let done: Vec<PathBuf> = open.into_iter().rev().map(|w| one(w, "/me")).collect();
    let mut each = done.clone();
    each.sort();
    each.dedup();
    assert_eq!(each.len(), 11);
    assert_eq!(
        names(all(&home.0, "shop").unwrap())[0],
        "2026-01-01-000000-11"
    );
    // One finished meanwhile is not written over either.
    let e = Written::begin(&done[0]).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
    assert!(Opened::at(&done[0]).is_ok());
}

/// One that is at work has its file locked; what a killed one left is taken away once it is old enough to be sure.
#[test]
fn an_unfinished_one_goes_when_nobody_writes_it() {
    let home = Home::new("left");
    let dir = made(&home.0, "shop").unwrap();
    let at_work = begin(&dir, "", "2026-01-01-000000").unwrap();
    let left = dir.join("2026-01-02-000000.tar.part");
    std::fs::write(&left, "").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    let at_works = dir.join("2026-01-01-000000.tar.part");
    for p in [&left, &at_works] {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(old).unwrap();
    }
    made(&home.0, "shop").unwrap();
    assert!(!left.exists() && at_works.exists());
    drop(at_work);
    assert!(!at_works.exists());
}

/// A lock that cannot be looked at may be held by a restore.
#[cfg(unix)] // WHY: the mode that keeps it from being opened
#[test]
fn a_lock_that_cannot_be_looked_at_is_at_work() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = Home::new("unlooked");
    drop(alone(&home.0, "shop").unwrap());
    assert!(at_work(&home.0).is_empty());
    let lock = folder(&home.0, "shop").join("restoring.lock");
    std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o0)).unwrap();
    // Root may open anything.
    if std::fs::File::open(&lock).is_err() {
        assert_eq!(at_work(&home.0), ["shop"]);
    }
}

#[test]
fn one_restore_of_a_stack_at_a_time() {
    let home = Home::new("alone");
    let held = alone(&home.0, "shop").unwrap();
    assert!(held.is_some() && alone(&home.0, "other").unwrap().is_some());
    assert!(alone(&home.0, "shop").unwrap().is_none());
    drop(held);
    assert!(alone(&home.0, "shop").unwrap().is_some());
}

/// Whoever ends deletes no file that another restore may have to put back, and none when that cannot be known.
/// The copy of the old data is a way back only once the new data is in place. Whoever restores may be killed anywhere before
/// that, and right after it.
#[test]
fn what_a_restore_keeps_is_no_way_back_before_it_is_done() {
    let home = Home::new("window");
    let dir = made(&home.0, "shop").unwrap();
    let stamp = "2026-12-26-150010";
    let last = one(begin(&dir, BEFORE, "2026-12-25-150010").unwrap(), "p");
    let kept = one(begin_before(&dir, stamp).unwrap(), "p");
    let shelf = || names(all(&home.0, "shop").unwrap());
    // Killed before its note: nothing was replaced.
    assert_eq!(shelf(), ["before-restore-2026-12-25-150010"]);
    drop(alone(&home.0, "shop").unwrap().unwrap());
    assert!(!kept.exists() && last.exists());
    // With its note it is needed.
    let kept = one(begin_before(&dir, stamp).unwrap(), "p");
    let of = |placed| note::Note {
        placed,
        kept: Some(kept.clone()),
        ..note::Note::default()
    };
    let mut held = note::Held::begin(&home.0, "1", of(false)).unwrap();
    drop(alone(&home.0, "shop").unwrap().unwrap());
    assert!(kept.exists() && kept_at(&kept) == Some(kept.clone()));
    assert_eq!(shelf().len(), 1);
    // Done.
    held.placed(Default::default()).unwrap();
    let both = [
        "before-restore-2026-12-26-150010",
        "before-restore-2026-12-25-150010",
    ];
    assert_eq!(shelf(), both);
    let back = dir.join("before-restore-2026-12-26-150010.tar");
    assert_eq!(kept_at(&kept), Some(back.clone()));
    // Killed between its note and the name.
    std::fs::rename(&back, &kept).unwrap();
    assert_eq!(shelf(), both);
    std::fs::rename(&back, &kept).unwrap();
    assert!(note::take_placed(&home.0, Path::new(""), |_| Ok(())).is_empty());
    assert_eq!(shelf(), both);
    // The name of one that is there is not given again.
    let next = begin_before(&dir, stamp).unwrap();
    assert!(next.path().ends_with("replacing-2026-12-26-150010-2.tar"));
}

/// Each step of an undo goes back one restore, each block by its own newest.
#[test]
fn an_undo_takes_what_was_not_undone_yet() {
    let home = Home::new("undo");
    let (home, me) = (&home.0, Path::new("/me"));
    let dir = made(home, "shop").unwrap();
    let put = |stamp: &str, blocks: &[&str], undid: &str| {
        let w = begin(&dir, BEFORE, stamp).unwrap();
        let name = named(w.path());
        let block = |n: &&str| crate::manifest::Block {
            name: (*n).to_owned(),
            ..Default::default()
        };
        let manifest = Manifest {
            format: FORMAT,
            folder: Manifest::word_of(me),
            undid: undid.into(),
            blocks: blocks.iter().map(block).collect(),
            ..Manifest::default()
        };
        w.finish(&manifest).unwrap();
        name
    };
    let next = |of: &[&str]| {
        let wanted = |b: &str| of.is_empty() || of.contains(&b);
        let next = to_undo(all(home, "shop").unwrap(), me, wanted)?;
        Some((named(&next.found.path), next.blocks))
    };
    let some = |file: &str, blocks: &[&str]| {
        let blocks = blocks.iter().map(|b| (*b).to_owned()).collect();
        Some((file.to_owned(), blocks))
    };
    assert_eq!(next(&[]), None);
    let both = put("2026-01-01-000000", &["db", "kafka"], "");
    let kafka = put("2026-01-02-000000", &["kafka"], "");
    assert_eq!(next(&[]), some(&kafka, &["kafka"]));
    assert_eq!(next(&["db"]), some(&both, &["db", "kafka"]));
    // One block of two, then the restore after it, then what is left.
    put("2026-01-03-000000", &["db"], &both);
    assert_eq!(next(&["db"]), None);
    assert_eq!(next(&[]), some(&kafka, &["kafka"]));
    put("2026-01-04-000000", &["kafka"], &kafka);
    assert_eq!(next(&[]), some(&both, &["kafka"]));
    put("2026-01-05-000000", &["kafka"], &both);
    assert_eq!(next(&[]), None);
    // A restore after an undo is one to undo.
    let again = put("2026-01-06-000000", &["db"], "");
    assert_eq!(next(&[]), some(&again, &["db"]));
    // One that does not read is not passed over.
    std::fs::write(dir.join("before-restore-2026-01-07-000000.tar"), "x").unwrap();
    let bad = next(&[]).unwrap();
    assert!(bad.0.contains("01-07") && bad.1.is_empty(), "{bad:?}");
}
