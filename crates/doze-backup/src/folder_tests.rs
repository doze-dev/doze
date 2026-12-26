#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::time::{Duration, SystemTime};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("dz-backup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn there_and_back(from: &Path, into: &Path) -> Vec<PathBuf> {
    let mut packed = Vec::new();
    pack(from, &mut packed).unwrap();
    unpack(packed.as_slice(), into).unwrap()
}

#[test]
fn a_folder_comes_back_as_it_was() {
    let (from, into) = (Dir::new("as-was"), Dir::new("as-was-back"));
    let (from, into) = (&from.0, &into.0);
    fs::create_dir_all(from.join("deep/er")).unwrap();
    fs::write(from.join("deep/er/file"), b"words").unwrap();
    fs::write(from.join("empty"), b"").unwrap();
    symlink("deep/er/file", from.join("link")).unwrap();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    let f = fs::File::options()
        .write(true)
        .open(from.join("empty"))
        .unwrap();
    f.set_modified(old).unwrap();
    fs::set_permissions(from.join("empty"), fs::Permissions::from_mode(0o600)).unwrap();
    // Nobody may write to it, and it has a file.
    fs::set_permissions(from.join("deep/er"), fs::Permissions::from_mode(0o500)).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(from.join("s")).unwrap();

    assert!(there_and_back(from, into).is_empty());
    let back = into.join("data");
    assert_eq!(fs::read(back.join("deep/er/file")).unwrap(), b"words");
    assert_eq!(fs::read(back.join("link")).unwrap(), b"words");
    let meta = fs::metadata(back.join("empty")).unwrap();
    assert_eq!((meta.mode() & 0o7777, meta.mtime()), (0o600, 1_000_000));
    assert_eq!(
        fs::metadata(back.join("deep/er")).unwrap().mode() & 0o777,
        0o500
    );
    assert!(
        !back.join("s").exists(),
        "a socket is nothing without its program"
    );
    for dir in [from.join("deep/er"), back.join("deep/er")] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[test]
fn what_is_in_a_folder_is_measured() {
    let dir = Dir::new("measure");
    assert_eq!(measure(&dir.0.join("none")).unwrap(), (false, 0));
    assert_eq!(measure(&dir.0).unwrap(), (false, 0));
    fs::write(dir.0.join("a"), b"12345").unwrap();
    assert_eq!(measure(&dir.0).unwrap(), (true, 5));
}

fn one(kind: EntryType, name: &str, link: &str) -> Vec<u8> {
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(kind);
    h.set_mode(0o4755);
    h.set_size(0);
    // Written by hand: the library itself refuses to write some of these.
    let raw = h.as_mut_bytes();
    raw[..name.len()].copy_from_slice(name.as_bytes());
    raw[157..157 + link.len()].copy_from_slice(link.as_bytes());
    h.set_cksum();
    let mut all = h.as_bytes().to_vec();
    all.extend([0; 1024]);
    all
}

#[test]
fn nothing_is_written_outside_the_folder() {
    let dir = Dir::new("outside");
    let into = dir.0.join("into");
    fs::create_dir_all(&into).unwrap();
    for name in ["/etc/x", "../x", "other/x", "data/../../x"] {
        for kind in [EntryType::Regular, EntryType::Directory] {
            let got = unpack(one(kind, name, "").as_slice(), &into);
            assert!(got.is_err(), "{name} {kind:?}");
        }
    }
    for (link, left) in [
        ("/etc/passwd", 1),
        ("../../x", 1),
        ("..", 1),
        ("sub/../x", 0),
        ("x", 0),
    ] {
        let _ = fs::remove_dir_all(into.join("data"));
        fs::create_dir_all(into.join("data")).unwrap();
        let got = unpack(one(EntryType::Symlink, "data/l", link).as_slice(), &into).unwrap();
        assert_eq!(got.len(), left, "{link}");
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1, "only `into`");
}

#[test]
fn a_file_loses_its_set_user_bit() {
    let dir = Dir::new("suid");
    unpack(one(EntryType::Regular, "data/x", "").as_slice(), &dir.0).unwrap();
    assert_eq!(
        fs::metadata(dir.0.join("data/x")).unwrap().mode() & 0o7000,
        0
    );
}
