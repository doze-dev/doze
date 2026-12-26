//! A set-up run under sudo makes what it keeps under the person's home as the person. It needs root and a user made for
//! it, so it runs only when asked, in a throwaway Linux container or VM, as root:
//!
//! `DOZE_UNDER_SUDO_UID=<uid of a user whose home's path contains "e2e"> under_sudo --nocapture`
//!
//! What it runs is `doze-names trust --ca --print`: the authority is made, and the script that needs root is shown.

#![cfg(all(unix, feature = "setup"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The person, or none: skipped.
fn person() -> Option<(u32, PathBuf)> {
    let Some(uid) = std::env::var("DOZE_UNDER_SUDO_UID").ok() else {
        eprintln!("under_sudo: skipped (DOZE_UNDER_SUDO_UID=<uid>, as root, runs it)");
        return None;
    };
    let uid: u32 = uid.parse().unwrap();
    assert!(uid != 0 && doze_os::privilege::is_privileged().unwrap());
    let home = doze_os::privilege::home_of(uid).expect("a user of this machine");
    assert!(
        home.to_string_lossy().contains("e2e"),
        "never a real home: {}",
        home.display()
    );
    Some((uid, home))
}

/// The set-up as sudo starts it: root, root's `HOME` (`sudo -H`), and who asked.
fn sudo(uid: u32) -> Output {
    Command::new(env!("CARGO_BIN_EXE_doze-names"))
        .args(["trust", "--ca", "--print", "shop.under-sudo.test"])
        .env_remove("DOZE_HOME")
        .env("HOME", "/root")
        .env("SUDO_UID", uid.to_string())
        .output()
        .unwrap()
}

/// Every file under `at` (itself too), links not followed.
fn tree(at: &Path) -> Vec<PathBuf> {
    let mut out = vec![at.to_path_buf()];
    if std::fs::symlink_metadata(at).unwrap().is_dir() {
        for e in std::fs::read_dir(at).unwrap() {
            out.extend(tree(&e.unwrap().path()));
        }
    }
    out
}

fn facts(at: &Path) -> (u32, u32, u32) {
    let m = std::fs::symlink_metadata(at).unwrap();
    (m.uid(), m.gid(), m.permissions().mode())
}

fn owned(uid: u32, home: &Path) {
    let all = tree(&home.join(".doze"));
    for at in &all {
        assert_eq!(facts(at).0, uid, "{}", at.display());
    }
    assert!(all.iter().any(|p| p.ends_with("ca/root.crt")), "{all:?}");
}

fn give(at: &Path, uid: u32) {
    std::os::unix::fs::lchown(at, Some(uid), Some(uid)).unwrap();
}

#[test]
fn root_makes_and_changes_nothing_under_the_persons_home() {
    let Some((uid, home)) = person() else { return };
    let doze = home.join(".doze");
    let _ = std::fs::remove_dir_all(&doze);

    // No ~/.doze yet: what is made is theirs, the folder itself too, and root's own home gets none.
    let out = sudo(uid);
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    owned(uid, &home);
    assert!(!Path::new("/root/.doze").exists());

    // ~/.doze/ca leads to a folder of root's: it stays as it was, inside and out.
    std::fs::remove_dir_all(doze.join("ca")).unwrap();
    let roots = std::env::temp_dir().join("under-sudo-roots");
    let _ = std::fs::remove_dir_all(&roots);
    std::fs::create_dir_all(&roots).unwrap();
    std::fs::set_permissions(&roots, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(roots.join("secret"), "root's").unwrap();
    std::os::unix::fs::symlink(&roots, doze.join("ca")).unwrap();
    give(&doze.join("ca"), uid);
    let before: Vec<_> = tree(&roots).iter().map(|p| (p.clone(), facts(p))).collect();
    let out = sudo(uid);
    assert!(
        !out.status.success(),
        "root's folder is not theirs to write"
    );
    let after: Vec<_> = tree(&roots).iter().map(|p| (p.clone(), facts(p))).collect();
    assert_eq!(before, after);

    // A hard link in a real folder: the file it is keeps its owner.
    std::fs::remove_file(doze.join("ca")).unwrap();
    std::fs::create_dir(doze.join("ca")).unwrap();
    give(&doze.join("ca"), uid);
    let secret = home.join("roots-secret");
    std::fs::write(&secret, "root's").unwrap();
    std::fs::hard_link(&secret, doze.join("ca/linked")).unwrap();
    let was = facts(&secret);
    assert!(sudo(uid).status.success());
    assert_eq!(facts(&secret), was);
    assert_eq!(was.0, 0);
}
