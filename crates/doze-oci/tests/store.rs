//! The blob store on the simulated disk: whatever happens, a name under `blobs/` holds the bytes of its digest.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::io::{self, Read};
use std::path::Path;

use doze_fs::fs::Fs;
use doze_fs::sim::{Cut, DataCut, Failure, NameCut, Op, SimFs};
use doze_oci::{BlobStore, Digest, Error};

const ROOT: &str = "/store";

fn open(fs: &SimFs) -> BlobStore<SimFs> {
    BlobStore::open(fs.clone(), Path::new(ROOT)).unwrap()
}

fn nothing_staged(fs: &SimFs) -> bool {
    let names = fs.names(Path::new("/store/blobs/sha256"));
    names.iter().all(|n| !n.starts_with(".ingest-"))
}

fn body(len: usize, salt: u8) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8 ^ salt).collect()
}

#[test]
fn put_then_read_and_list() {
    let fs = SimFs::new();
    let store = open(&fs);
    let small = store.put(b"hello").unwrap();
    assert_eq!(small, Digest::of(b"hello"));
    let big = body(200_000, 7);
    let (digest, len) = store.put_from(&big[..], None, None).unwrap();
    assert_eq!((digest.clone(), len), (Digest::of(&big), 200_000));
    assert_eq!(store.read(&small, 1024).unwrap(), b"hello");
    assert_eq!(store.read(&digest, 1 << 20).unwrap(), big);
    assert!(matches!(
        store.read(&digest, 1024),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(store.size(&small).unwrap(), Some(5));
    let mut expect = vec![(small.clone(), 5), (digest.clone(), 200_000)];
    expect.sort();
    assert_eq!(store.list().unwrap(), expect);
    assert!(store.verify(&digest).unwrap());
    assert!(nothing_staged(&fs));
}

#[test]
fn the_same_blob_twice_is_one_blob() {
    let fs = SimFs::new();
    let store = open(&fs);
    let a = store.put(b"same").unwrap();
    let renames = fs.count(Op::Rename);
    assert_eq!(store.put(b"same").unwrap(), a);
    assert_eq!(
        fs.count(Op::Rename),
        renames,
        "the second put found it there"
    );
    assert_eq!(store.list().unwrap().len(), 1);
    assert!(nothing_staged(&fs));
}

#[test]
fn a_wrong_digest_is_refused_and_leaves_nothing() {
    let fs = SimFs::new();
    let store = open(&fs);
    let claimed = Digest::of(b"what the registry promised");
    let got = store.put_from(&b"what it sent"[..], Some(&claimed), None);
    assert!(matches!(got, Err(Error::DigestMismatch { .. })));
    assert!(store.list().unwrap().is_empty());
    assert!(nothing_staged(&fs));
    assert!(
        store
            .put_from(&b"what the registry promised"[..], Some(&claimed), None)
            .is_ok()
    );
}

#[test]
fn an_overlong_source_is_cut_off() {
    let fs = SimFs::new();
    let store = open(&fs);
    let got = store.put_from(io::repeat(1).take(10_000_000), None, Some(100_000));
    assert!(matches!(got, Err(Error::TooLarge { .. })));
    assert!(
        fs.count(Op::Write) <= 3,
        "it stopped at the limit and did not write 10 MB"
    );
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn a_source_that_fails_leaves_nothing() {
    struct Broken(usize);
    impl Read for Broken {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0 == 0 {
                return Err(io::Error::other("connection reset"));
            }
            self.0 -= 1;
            buf.fill(9);
            Ok(buf.len())
        }
    }
    let fs = SimFs::new();
    let store = open(&fs);
    assert!(matches!(
        store.put_from(Broken(2), None, None),
        Err(Error::Io(_))
    ));
    assert!(store.list().unwrap().is_empty());
    assert!(nothing_staged(&fs));
}

#[test]
fn missing_and_removed() {
    let fs = SimFs::new();
    let store = open(&fs);
    let ghost = Digest::of(b"never stored");
    assert!(matches!(store.read(&ghost, 10), Err(Error::NotFound(_))));
    assert_eq!(store.size(&ghost).unwrap(), None);
    assert!(!store.remove(&ghost).unwrap());
    let d = store.put(b"x").unwrap();
    assert!(store.remove(&d).unwrap());
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn rot_is_noticed() {
    let fs = SimFs::new();
    let store = open(&fs);
    let d = store.put(b"good bytes").unwrap();
    let (file, _) = fs.open_or_create(&store.path(&d)).unwrap();
    doze_fs::fs::FsFile::write_all_at(&file, b"X", 0).unwrap();
    assert!(!store.verify(&d).unwrap());
}

#[test]
fn a_stray_file_is_not_a_blob() {
    let fs = SimFs::new();
    let store = open(&fs);
    fs.open_or_create(Path::new("/store/blobs/sha256/.DS_Store"))
        .unwrap();
    store.put(b"x").unwrap();
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn every_disk_failure_leaves_the_store_sound() {
    let blob = body(150_000, 3);
    for op in [
        Op::Create,
        Op::Write,
        Op::Truncate,
        Op::Fsync,
        Op::Rename,
        Op::DirSync,
    ] {
        for failure in [Failure::Io, Failure::Full] {
            let fs = SimFs::new();
            let store = open(&fs);
            store.put(b"already here").unwrap();
            fs.fail(op, 1, failure);
            let got = store.put_from(&blob[..], None, None);
            fs.clear_faults();
            sound(&store);
            match got {
                Ok((d, _)) => assert_eq!(store.read(&d, 1 << 20).unwrap(), blob),
                Err(_) => assert!(
                    store.put_from(&blob[..], None, None).is_ok(),
                    "{op:?} {failure:?}: a retry works"
                ),
            }
        }
    }
}

/// Stops the process after each operation of a put in turn, cuts the power every way the disk can lose data, and
/// opens the store again: every blob listed must be whole, the one acknowledged before must still be there, and
/// the put must work when tried again.
#[test]
fn a_power_cut_at_any_point_never_leaves_a_torn_blob() {
    let blob = body(150_000, 5);
    let total = {
        let fs = SimFs::new();
        let store = open(&fs);
        let before = fs.ops();
        store.put_from(&blob[..], None, None).unwrap();
        fs.ops() - before
    };
    assert!(total >= 5, "create, write, flush, rename, flush: {total}");
    let mut cuts = 0;
    for stop in 0..=total {
        for data in [
            DataCut::Drop,
            DataCut::Keep,
            DataCut::Zero,
            DataCut::Prefix,
            DataCut::Pages,
        ] {
            for names in [NameCut::Durable, NameCut::Volatile, NameCut::Random] {
                let fs = SimFs::new();
                let store = open(&fs);
                let kept = store.put(b"acknowledged before the cut").unwrap();
                fs.halt_after(stop);
                let acked = store.put_from(&blob[..], None, None).is_ok();
                let after = fs.power_cut(Cut {
                    data,
                    names,
                    seed: stop * 31 + cuts,
                });
                let store = open(&after);
                sound(&store);
                assert!(
                    store.size(&kept).unwrap().is_some(),
                    "stop {stop} {data:?} {names:?}: lost a durable blob"
                );
                if acked {
                    assert_eq!(
                        store.read(&Digest::of(&blob), 1 << 20).unwrap(),
                        blob,
                        "stop {stop}: acknowledged, then lost"
                    );
                }
                assert!(nothing_staged(&after));
                assert!(store.put_from(&blob[..], None, None).is_ok());
                cuts += 1;
            }
        }
    }
    assert!(cuts >= 75);
}

/// Every blob the store lists hashes to its name.
fn sound(store: &BlobStore<SimFs>) {
    for (digest, _) in store.list().unwrap() {
        assert!(store.verify(&digest).unwrap(), "{digest} is torn");
    }
}

fn stage(fs: &SimFs, path: &str, bytes: &[u8]) {
    doze_fs::fs::create_dirs_durably(fs, Path::new(path).parent().unwrap()).unwrap();
    let (file, _) = fs.open_or_create(Path::new(path)).unwrap();
    doze_fs::fs::FsFile::write_all_at(&file, bytes, 0).unwrap();
}

#[test]
fn a_staged_file_is_adopted_without_being_written_again() {
    let fs = SimFs::new();
    let store = open(&fs);
    let blob = body(300_000, 9);
    stage(&fs, "/uploads/u1/data", &blob);
    let writes = fs.count(Op::Write);
    let staged = store
        .check_staged(Path::new("/uploads/u1/data"), Some(&Digest::of(&blob)))
        .unwrap();
    assert_eq!(
        (staged.digest().clone(), staged.len()),
        (Digest::of(&blob), 300_000)
    );
    assert_eq!(store.adopt(staged).unwrap(), (Digest::of(&blob), 300_000));
    assert_eq!(
        fs.count(Op::Write),
        writes,
        "not one byte was written to take it in"
    );
    assert_eq!(store.read(&Digest::of(&blob), 1 << 20).unwrap(), blob);
    assert!(
        fs.contents(Path::new("/uploads/u1/data")).is_none(),
        "it moved"
    );
}

#[test]
fn a_staged_file_that_is_something_else_is_refused_and_left_alone() {
    let fs = SimFs::new();
    let store = open(&fs);
    stage(&fs, "/uploads/u1/data", b"what was sent");
    let got = store.check_staged(
        Path::new("/uploads/u1/data"),
        Some(&Digest::of(b"what was promised")),
    );
    assert!(matches!(got, Err(Error::DigestMismatch { .. })));
    assert_eq!(
        fs.contents(Path::new("/uploads/u1/data")).unwrap(),
        b"what was sent"
    );
    assert!(store.list().unwrap().is_empty());
    assert!(matches!(
        store.check_staged(Path::new("/uploads/none"), None),
        Err(Error::Io(_))
    ));
}

#[test]
fn adopting_what_the_store_has_removes_the_staged_copy() {
    let fs = SimFs::new();
    let store = open(&fs);
    let d = store.put(b"already here").unwrap();
    stage(&fs, "/uploads/u1/data", b"already here");
    let staged = store
        .check_staged(Path::new("/uploads/u1/data"), None)
        .unwrap();
    assert_eq!(store.adopt(staged).unwrap().0, d);
    assert!(fs.contents(Path::new("/uploads/u1/data")).is_none());
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn a_staged_file_changed_after_the_check_is_not_adopted() {
    let fs = SimFs::new();
    let store = open(&fs);
    stage(&fs, "/uploads/u1/data", b"checked");
    let staged = store
        .check_staged(Path::new("/uploads/u1/data"), None)
        .unwrap();
    stage(&fs, "/uploads/u1/data", b"checked, then appended to");
    assert!(store.adopt(staged).is_err());
    assert!(store.list().unwrap().is_empty());
}

/// The power goes after each operation of an adoption in turn: the store never lists a torn blob, an adoption that
/// was acknowledged is there after, and the bytes are never lost from both places while unacknowledged.
#[test]
fn a_power_cut_during_an_adoption_loses_nothing() {
    let blob = body(150_000, 4);
    let digest = Digest::of(&blob);
    let run = |stop: Option<u64>| {
        let fs = SimFs::new();
        let store = open(&fs);
        stage(&fs, "/uploads/u1/data", &blob);
        let (file, _) = fs.open_or_create(Path::new("/uploads/u1/data")).unwrap();
        doze_fs::fs::FsFile::sync_data(&file).unwrap();
        fs.sync_dir(Path::new("/uploads/u1")).unwrap();
        let before = fs.ops();
        if let Some(stop) = stop {
            fs.halt_after(stop);
        }
        let acked = store
            .check_staged(Path::new("/uploads/u1/data"), Some(&digest))
            .and_then(|s| store.adopt(s))
            .is_ok();
        (fs.clone(), acked, fs.ops() - before)
    };
    let (_, acked, total) = run(None);
    assert!(acked && total >= 4, "flush, flush, rename, flush: {total}");
    for stop in 0..=total {
        for data in [
            DataCut::Drop,
            DataCut::Keep,
            DataCut::Zero,
            DataCut::Prefix,
            DataCut::Pages,
        ] {
            for names in [NameCut::Durable, NameCut::Volatile, NameCut::Random] {
                let (fs, acked, _) = run(Some(stop));
                let after = fs.power_cut(Cut {
                    data,
                    names,
                    seed: stop * 17 + 3,
                });
                let store = open(&after);
                sound(&store);
                let kept = store.size(&digest).unwrap().is_some();
                let still_staged = after
                    .contents(Path::new("/uploads/u1/data"))
                    .is_some_and(|b| b == blob);
                assert!(
                    !acked || kept,
                    "stop {stop} {data:?} {names:?}: acknowledged, then lost"
                );
                assert!(
                    kept || still_staged,
                    "stop {stop} {data:?} {names:?}: the bytes are in neither place"
                );
            }
        }
    }
}
