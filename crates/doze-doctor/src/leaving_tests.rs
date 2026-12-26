//! The link on the `PATH` is taken away only when doze made it for this doze, and root's parts each run whatever came of
//! the others.
#![allow(clippy::unwrap_used)]

use super::*;
use doze_names::setup::{By, Daemon, Os, Paths, Setup};
use std::os::unix::fs::symlink;
use std::process::Command;

fn machine(root: &Path) -> Machine {
    Machine {
        setup: Setup {
            os: Os::Mac,
            paths: Paths::under(root),
            home: root.join("home"),
            daemon: Daemon {
                program: root.join("doze"),
                args: Vec::new(),
            },
            user: Some((501, 20)),
            by: By::Doze,
            leaves_older: false,
        },
        zone_off: false,
        homes: Ok(Vec::new()),
    }
}

fn file(at: &Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, "").unwrap();
}

fn sh(script: &str) -> bool {
    let out = Command::new("/bin/sh").args(["-c", script]).output();
    out.unwrap().status.success()
}

/// A path with everything in it that a shell acts on is only ever a path: the link goes, and nothing of it runs.
#[test]
fn a_links_script_runs_nothing_of_its_paths() {
    let dir = tempfile::tempdir().unwrap();
    let name = "a $(touch ran) `touch ran` 'q' \"d\"\ntouch ran\nb";
    let (at, to) = (dir.path().join(name), dir.path().join(format!("to {name}")));
    symlink(&to, &at).unwrap();
    let plan = Link { at: at.clone(), to }.plan();
    let out = Command::new("/bin/sh")
        .args(["-c", &plan.script])
        .current_dir(dir.path())
        .output();
    assert!(out.unwrap().status.success());
    assert!(std::fs::symlink_metadata(&at).is_err());
    assert!(!dir.path().join("ran").exists());
}

/// What is at `/usr/local/bin/doze`, against whether it is this doze's to remove: from `dns-setup --uninstall`, and from
/// `uninstall`, which also takes a link that leads nowhere now.
#[test]
fn a_link_is_ours_only_when_it_leads_to_this_doze() {
    // (what, the link's text, whether that is there, ours, ours when a dead one counts)
    let rows = [
        ("this doze", "{root}/doze", true, true, true),
        (
            "the app's other program",
            "{root}/A/Doze.app/Contents/MacOS/doze-app",
            true,
            true,
            true,
        ),
        ("another doze", "{root}/other/doze", true, false, false),
        (
            "a doze that is gone",
            "{root}/gone/doze",
            false,
            false,
            true,
        ),
        (
            "another program that is gone",
            "{root}/gone/thing",
            false,
            false,
            false,
        ),
        (
            "Homebrew's, by a relative path",
            "../Cellar/doze/0.3.0/bin/doze",
            false,
            false,
            false,
        ),
        (
            "Homebrew's, by its full path",
            "{root}/homebrew/Caskroom/doze/doze",
            true,
            false,
            false,
        ),
    ];
    for (what, to, there, ours, ours_or_dead) in rows {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let m = machine(&root);
        // This doze is the app's own program, linked from `<root>/doze` too.
        let own = root.join("A/Doze.app/Contents/MacOS/doze");
        file(&own);
        symlink(&own, root.join("doze")).unwrap();
        let to = PathBuf::from(to.replace("{root}", &root.display().to_string()));
        if there && !to.exists() {
            file(&to);
        }
        let at = m.paths().path_link.clone();
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        symlink(&to, &at).unwrap();
        assert_eq!(link(&m, &own, false).is_some(), ours, "{what}");
        assert_eq!(link(&m, &own, true).is_some(), ours_or_dead, "{what}");
        if let Some(l) = link(&m, &own, true) {
            assert!(sh(&l.plan().script), "{what}");
            assert!(std::fs::symlink_metadata(&at).is_err(), "{what}");
        }
    }
}

#[test]
fn a_file_is_no_link_and_a_link_changed_since_the_look_stays() {
    let dir = tempfile::tempdir().unwrap();
    let m = machine(dir.path());
    let own = dir.path().join("doze");
    file(&own);
    let at = m.paths().path_link.clone();
    file(&at);
    assert_eq!(link(&m, &own, true), None, "a program put there by hand");
    std::fs::remove_file(&at).unwrap();
    symlink(&own, &at).unwrap();
    let plan = link(&m, &own, true).unwrap().plan();
    std::fs::remove_file(&at).unwrap();
    symlink("/elsewhere/doze", &at).unwrap();
    assert!(sh(&plan.script));
    assert!(std::fs::symlink_metadata(&at).is_ok(), "no longer ours");
}

/// Each part that fails, with an error in its middle under `set -e`: the parts after it ran, the failed one stopped where
/// it failed, the script says it failed, and the last part ran only when none did.
#[test]
fn a_part_that_fails_stops_itself_and_the_last_and_nothing_else() {
    for failing in [None, Some(0), Some(1), Some(2)] {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: String| dir.path().join(name);
        let part = |i: usize| {
            let stop = if failing == Some(i) { "false\n" } else { "" };
            let done = at(format!("{i}"));
            Plan::root(
                "p",
                Shell::Sh,
                format!("set -e\n{stop}touch {}\n", done.display()),
            )
        };
        let last = Plan::root(
            "l",
            Shell::Sh,
            format!("touch {}\n", at("last".into()).display()),
        );
        let one = each(&[part(0), part(1), part(2)], Some(&last)).unwrap();
        assert_eq!(sh(&one.script), failing.is_none(), "{failing:?}");
        for i in 0..3 {
            assert_eq!(
                at(i.to_string()).exists(),
                failing != Some(i),
                "{failing:?} {i}"
            );
        }
        assert_eq!(at("last".into()).exists(), failing.is_none(), "{failing:?}");
    }
    assert!(each(&[], None).is_none());
}
