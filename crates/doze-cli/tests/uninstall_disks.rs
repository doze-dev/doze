//! `doze uninstall` of a home with a disk mounted in it: whoever put it there keeps all that is on it, and is told before.
#![cfg(any(target_os = "macos", target_os = "linux"))] // WHY: the engine, the link and the sh script
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/disk.rs"]
mod disk;
#[path = "support/uninstall_world.rs"]
mod world;

use disk::Disk;
use world::{NONE, Part, World, on_the_sandbox, write};

/// Anywhere in the home: under a project, a project itself, the engine's data, all backups, a folder of doze's own, a folder
/// doze does not know. All that has the disk in it stays, with and without --delete-data, and the rest goes.
#[test]
fn a_disk_in_the_home_is_never_emptied() {
    // (where it is mounted, what stays whole for it, a file of that)
    let rows = [
        (
            "projects/shop-1/clusters/a disk",
            "projects/shop-1",
            Some("clusters/db/base"),
        ),
        ("projects/shop-1", "projects/shop-1", None),
        ("projects", "projects", None),
        (
            "containers/data/layers/x",
            "containers/data",
            Some("FORMAT"),
        ),
        ("backups/shop", "backups/shop", None),
        ("cache", "cache", None),
        ("modules/doze", "modules/doze", None),
        ("letters/disk", "letters", Some("one.txt")),
    ];
    for (at, stays, beside) in rows {
        let w = World::new("disk", &[Part::Data]);
        let home = w.sb.home();
        write(&home.join("projects/blog-1/project.json"), world::RECORD);
        write(&home.join("containers/data/FORMAT"), "2");
        write(&home.join("containers/data/store/x"), "image");
        write(&home.join("letters/one.txt"), "mine");
        let Some(disk) = Disk::on(&home.join(at), &w.at("disk")) else {
            return;
        };
        let film = home.join(at).join("film");
        for args in [
            &["uninstall", "--dry-run"][..],
            &["uninstall", "--dry-run", "--delete-data"],
            &["--yes", "uninstall"],
            &["--yes", "uninstall", "--delete-data"],
        ] {
            let ran = w.doze(NONE, args);
            assert_eq!(ran.code, 0, "{at}: {args:?}: {}", ran.stderr);
            assert!(film.is_file(), "{at}: {args:?}: {}", ran.stdout);
            if let Some(beside) = beside {
                assert!(home.join(stays).join(beside).is_file(), "{at}: {args:?}");
            }
            let whole = format!("{}: ", home.join(stays).display());
            let mut lines = ran.stdout.lines();
            let said = lines.any(|l| l.contains(&whole) && l.contains("disk"));
            assert!(said, "{at}: {args:?}: {}", ran.stdout);
            assert!(!ran.stdout.contains("the data in doze's folder"), "{at}");
        }
        // What has no disk in it went.
        for (goes, file) in [
            ("letters", "one.txt"),
            ("containers/data", "store/x"),
            ("projects", "blog-1/project.json"),
        ] {
            // Under the disk that is mounted there it is not to be seen.
            let gone = !home.join(goes).join(file).exists();
            assert_eq!(gone, goes != stays || goes == at, "{at}: {goes}");
        }
        drop(disk);
    }
}

/// One that is mounted while the password is waited for was in no list: what it is in stays, and that is said.
#[test]
fn a_disk_that_comes_while_the_password_waits_is_not_emptied() {
    let mut w = World::new("disk", &[Part::Names, Part::Data, Part::Program]);
    let (root, home, beside) = (w.sb.root.clone(), w.sb.home(), w.at("disk"));
    let at = home.join("projects/shop-1/disk");
    let film = at.join("film");
    let disk = std::rc::Rc::new(std::cell::RefCell::new(None));
    let theirs = disk.clone();
    w.host.root = Some(Box::new(move |plan| {
        *theirs.borrow_mut() = Disk::on(&at, &beside);
        on_the_sandbox(&root, plan)
    }));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    if disk.borrow().is_none() {
        return;
    }
    assert_eq!(ran.code, 10, "{}", ran.stdout);
    assert!(film.is_file() && w.has(Part::Data) && w.has(Part::Program));
    for said in ["a disk is mounted there since you were asked", "unmount it"] {
        assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
    }
    disk.borrow_mut().take();
}
