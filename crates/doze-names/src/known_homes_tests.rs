//! Which homes are written into a person's file, and which are taken out of it.
#![allow(clippy::unwrap_used)]

use super::{gone, in_temp, known, remember_in};
use std::path::{Path, PathBuf};

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("doze-homes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A home of that name, there.
fn home(d: &Path, name: &str) -> PathBuf {
    let h = d.join(name);
    std::fs::create_dir_all(h.join("ca")).unwrap();
    h
}

#[test]
fn a_home_is_recorded_once_and_never_the_persons_own() {
    let d = folder("once");
    let (person, other) = (home(&d, "person"), home(&d, "other"));
    remember_in(&person, &person);
    assert!(known(&person).unwrap().is_empty() && !person.join("homes").exists());
    remember_in(&person, &other);
    remember_in(&person, &other);
    assert_eq!(known(&person).unwrap(), [other]);
    let _ = std::fs::remove_dir_all(&d);
}

/// Any load of an authority takes the deleted ones out, the person's own included, which is no line of the file.
#[test]
fn homes_that_were_deleted_are_taken_out_and_the_others_keep_their_order() {
    let d = folder("gone");
    let person = home(&d, "person");
    let (a, b, c) = (home(&d, "a"), home(&d, "b"), home(&d, "c"));
    for h in [&a, &b, &c] {
        remember_in(&person, h);
    }
    std::fs::remove_dir_all(&b).unwrap();
    remember_in(&person, &person);
    assert_eq!(known(&person).unwrap(), [a.clone(), c.clone()]);
    // With nothing to change it is not written again.
    let before = std::fs::metadata(person.join("homes"))
        .unwrap()
        .modified()
        .unwrap();
    remember_in(&person, &a);
    let after = std::fs::metadata(person.join("homes"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(before, after);
    // Back, it is recorded by its next load.
    remember_in(&person, &home(&d, "b"));
    assert_eq!(known(&person).unwrap(), [a, c, b]);
    let _ = std::fs::remove_dir_all(&d);
}

/// Kept: what is there, and what may be on a disk that is not connected.
#[test]
fn a_home_whose_disk_may_be_away_is_not_gone() {
    let d = folder("away");
    let there = home(&d, "there");
    assert!(!gone(&there));
    assert!(gone(&d.join("deleted")) && gone(&d.join("deleted/project/.home")));
    // Where a disk is mounted there is an empty folder while it is not.
    let mount = d.join("mount");
    std::fs::create_dir_all(&mount).unwrap();
    assert!(!gone(&mount.join("home")));
    assert!(!gone(Path::new("no/whole/path")));
    #[cfg(unix)]
    {
        for away in [
            "/Volumes/no-such-disk/h",
            "/mnt/no-such-disk/h",
            "/no-such-disk/h",
        ] {
            assert!(!gone(Path::new(away)), "{away}");
        }
        let link = d.join("link");
        std::os::unix::fs::symlink(d.join("nowhere"), &link).unwrap();
        assert!(!gone(&link) && !gone(&link.join("home")));
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_temporary_folder_is_told_from_a_persons() {
    assert!(in_temp(&std::env::temp_dir().join("h")));
    assert!(in_temp(&std::env::temp_dir().join("trial/doze/h")));
    assert!(!in_temp(Path::new("/home/ann/.doze")));
    #[cfg(unix)]
    assert!(in_temp(Path::new("/tmp/h")));
}

/// A trial's home is written nowhere; the person's file in a temporary folder is a test's own.
#[test]
fn a_passing_home_is_kept_out_of_a_persons_file_only() {
    use super::records;
    let (person, trial) = (Path::new("/home/ann/.doze"), std::env::temp_dir().join("h"));
    assert!(!records(person, &trial));
    assert!(records(person, Path::new("/home/ann/work/.doze")));
    assert!(records(&std::env::temp_dir().join("person"), &trial));
    assert!(!records(person, person));
}

/// Any error but that there is none says nothing of what is in it: the home is added at its end, and the others stay.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_loses_no_home() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = folder("unread");
    let person = home(&d, "person");
    let (a, b, c) = (home(&d, "a"), home(&d, "b"), home(&d, "c"));
    remember_in(&person, &a);
    remember_in(&person, &b);
    let file = person.join("homes");
    let mode = |m| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m)).unwrap();
    // Not to be read, and to be written to.
    mode(0o200);
    remember_in(&person, &c);
    mode(0o600);
    assert_eq!(known(&person).unwrap(), [a.clone(), b.clone(), c.clone()]);
    // Nor to be written to: it is as it was.
    mode(0o000);
    remember_in(&person, &home(&d, "d"));
    mode(0o600);
    assert_eq!(known(&person).unwrap(), [a, b, c]);
    let _ = std::fs::remove_dir_all(&d);
}

/// None is only what no file says.
#[test]
fn a_list_that_cannot_be_read_is_not_an_empty_one() {
    let d = folder("list");
    let list = d.join("homes");
    assert!(known(&d).unwrap().is_empty());
    std::fs::create_dir(&list).unwrap();
    let said = known(&d).unwrap_err().to_string();
    assert!(said.contains(&doze_os::fs::shown(&list)), "{said}");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn a_line_that_is_no_utf8_stays_as_it_is() {
    use std::os::unix::ffi::OsStrExt as _;
    let d = folder("bytes");
    let (person, a, c) = (home(&d, "person"), home(&d, "a"), home(&d, "c"));
    let odd = b"/Volumes/disk/\xff";
    let was = [a.as_os_str().as_bytes(), b"\n", odd, b"\n"].concat();
    std::fs::write(person.join("homes"), &was).unwrap();
    remember_in(&person, &c);
    let now = std::fs::read(person.join("homes")).unwrap();
    assert_eq!(now, [&was, c.as_os_str().as_bytes(), b"\n"].concat());
    assert_eq!(known(&person).unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(&d);
}
