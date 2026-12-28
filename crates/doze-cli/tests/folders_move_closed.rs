//! Windows renames no folder with an open file in it. Each command that moves a state folder is run here as it has to go there:
//! a lock of doze's own that is open in a folder at its rename is an error on every system.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[allow(dead_code)]
#[path = "support/checkouts.rs"]
mod checkouts;
#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use checkouts::{APP, World, has, holds, serves};
use doze_projects::StackKey;
use std::path::{Path, PathBuf};

fn world() -> Option<World> {
    doze_os::fs::keep_to_windows(true);
    setup::sockets().then(World::new)
}

/// An old folder of the project's own, as `-c <folder>` was named.
fn old_name(w: &World, project: &Path) -> StackKey {
    let slug = doze_projects::legacy::legacy_slugs(project).pop().unwrap();
    let old = StackKey::new(w.sb.home().join("projects").join(slug));
    has(&old, false);
    doze_projects::update(old.dir(), |p| {
        p.config = project.join("doze.hcl").to_string_lossy().into_owned();
        p.name = "shop".into();
    })
    .unwrap();
    old
}

/// `own`: the project has data of its own by then, which goes aside; else only what a lock is in.
#[test]
fn data_is_taken_over_and_given_back() {
    for own in [false, true] {
        let Some(w) = world() else { return };
        let old = w.ran(&w.project("a"), true, false);
        let here: PathBuf = w.at("b");
        std::fs::rename(w.at("a"), &here).unwrap();
        let new = w.key(&here);
        if own {
            w.ok(&here, &["up", "--start-empty"]);
            w.ok(&here, &["down"]);
            std::fs::write(new.dir().join("own"), "").unwrap();
        }
        w.ok(&here, &["up", "--take-data"]);
        assert!(serves(&new) && holds(&new, false) && !old.dir().exists());
        w.ok(&here, &["down"]);
        w.ok(&here, &["up", "--give-data-back"]);
        assert!(serves(&new) && !holds(&new, false) && holds(&old, false));
        assert_eq!(new.dir().join("own").exists(), own);
        w.ok(&here, &["down"]);
    }
}

/// By each command that starts the stack, and by an `up` beside another.
#[test]
fn an_old_folder_is_adopted() {
    for args in [&["up"][..], &["wake", "notes"], &["down"]] {
        let Some(w) = world() else { return };
        let shop = w.project("shop");
        let old = old_name(&w, &shop);
        let named = ["-c", shop.to_str().unwrap()];
        w.ok(&shop, &[&named, args].concat());
        assert!(
            holds(&w.key(&shop), false) && !old.dir().exists(),
            "{args:?}"
        );
        w.ok(&shop, &["down"]);
    }
}

/// Nothing is left of the folder that was made to take a lock in, where the old one stays.
#[test]
fn what_was_made_for_the_lock_goes_again() {
    let Some(w) = world() else { return };
    let shop = w.project("shop");
    let old = old_name(&w, &shop);
    std::fs::create_dir_all(old.run_dir()).unwrap();
    let lock = std::fs::File::create(old.run_dir().join("doze.daemon.lock")).unwrap();
    lock.lock().unwrap();
    let named = ["-c", shop.to_str().unwrap()];
    assert_ne!(w.run(&shop, &[&named[..], &["up"]].concat()).code, 0);
    assert!(holds(&old, false) && !w.key(&shop).dir().exists());
    lock.unlock().unwrap();
    w.ok(&shop, &[&named[..], &["up", "--start-empty"]].concat());
    w.ok(&shop, &["down"]);
    w.ok(&shop, &[&named[..], &["up", "--take-data"]].concat());
    assert!(holds(&w.key(&shop), false) && !old.dir().exists());
    w.ok(&shop, &["down"]);
}

/// The move itself fails, whichever way it goes: what is in its way is open in the old folder, or that cannot be renamed.
#[test]
fn what_was_made_for_the_lock_goes_when_the_move_fails() {
    // Only macOS has a flag that a person may set on a folder to keep its name.
    for windows in [true, false]
        .into_iter()
        .filter(|w| *w || cfg!(target_os = "macos"))
    {
        let Some(w) = world() else { return };
        doze_os::fs::keep_to_windows(windows);
        let shop = w.project("shop");
        let old = old_name(&w, &shop);
        std::fs::create_dir_all(old.run_dir()).unwrap();
        let flag = |to: &str| {
            let chflags = std::process::Command::new("/usr/bin/chflags")
                .arg(to)
                .arg(old.dir())
                .status();
            assert!(chflags.unwrap().success());
        };
        let open = windows.then(|| doze_os::fs::Opened::at(&old.dir().join("engine")));
        if !windows {
            flag("uchg");
        }
        let named = ["-c", shop.to_str().unwrap()];
        let ran = w.run(&shop, &[&named[..], &["up"]].concat());
        if !windows {
            flag("nouchg");
        }
        drop(open);
        assert!(
            ran.code != 0 && ran.stderr.contains("could not be moved"),
            "{}",
            ran.stderr
        );
        assert_eq!(
            ran.stderr.contains("another doze may be starting it"),
            windows
        );
        let new = w.key(&shop);
        assert!(
            holds(&old, false) && !new.dir().exists(),
            "windows: {windows}"
        );
        w.ok(&shop, &[&named[..], &["up"]].concat());
        assert!(holds(&new, false) && !old.dir().exists());
        w.ok(&shop, &["down"]);
    }
}

#[test]
fn a_state_folder_is_deleted() {
    let Some(w) = world() else { return };
    let shop = w.project("shop");
    w.ok(&shop, APP);
    w.ok(&shop, &["down"]);
    let dir = w.key(&shop).dir().to_path_buf();
    std::fs::remove_file(w.key(&shop).record()).unwrap();
    doze_daemon::state_folder::delete(&w.sb.home(), &dir).unwrap();
    assert!(!dir.exists());
}
