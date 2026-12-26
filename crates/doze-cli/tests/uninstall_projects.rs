//! The projects' folders in a doze home, and folders of projects elsewhere in it, in a sandbox: what goes with
//! `--delete-data`, what is not doze's there, and a run that stopped halfway through one.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use std::os::unix::fs::PermissionsExt as _;
use world::{NONE, Part, World, write};

const DELETE: [&str; 3] = ["--yes", "uninstall", "--delete-data"];

/// A `DOZE_HOME` is shown to be doze's by its projects. One that a run could not finish, or was killed in, still is.
#[test]
fn a_run_that_stopped_halfway_through_a_project_is_finished_by_the_next() {
    let mut w = World::new("halfway", &[Part::Data]);
    w.of_a_doze_home();
    let closed = "clusters/db/closed";
    write(&w.at("home/projects/shop-1").join(closed).join("f"), "x");
    let mode = |at: &str, m| {
        let at = w.at("home/projects").join(at).join(closed);
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(m)).unwrap();
    };
    mode("shop-1", 0o500);
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 10, "{}{}", ran.stdout, ran.stderr);
    mode(".going-shop-1", 0o700);
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
    assert!(!w.sb.home().exists(), "{}", ran.stdout);

    // Killed once the record was gone.
    let mut w = World::new("killed", &[]);
    w.of_a_doze_home();
    write(
        &w.at("home/projects/.going-shop-1/run/doze.daemon.lock"),
        "uninstall\n",
    );
    write(&w.at("home/projects/.going-shop-1/clusters/db/base"), "x");
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
    assert!(!w.sb.home().exists(), "{}", ran.stdout);
}

/// A person's file right in a project's folder, or in its `run`, is named. In their own home it goes with the data they asked
/// to delete; in a `DOZE_HOME` it stays.
#[test]
fn a_file_of_the_persons_in_a_projects_folder_is_named() {
    for own in [true, false] {
        let mut w = World::new("notes", &[Part::Files, Part::Data]);
        if !own {
            w.of_a_doze_home();
        }
        let theirs = ["my-notes.txt", "run/letter"].map(|f| w.at("home/projects/shop-1").join(f));
        for at in &theirs {
            write(at, "mine");
        }
        write(&w.at("home/projects/shop-1/run/doze.pid"), "1\n");
        let dry = w.doze(NONE, &["uninstall", "--dry-run", "--delete-data"]);
        let ran = w.doze(NONE, &DELETE);
        assert_eq!(ran.code, 0, "{own}: {}{}", ran.stdout, ran.stderr);
        for at in &theirs {
            let (goes, stays) = dry
                .stdout
                .split_once("This stays")
                .unwrap_or((&dry.stdout, ""));
            let named = if own { goes } else { stays };
            assert!(
                named.contains(&at.display().to_string()),
                "{own}: {}",
                dry.stdout
            );
            assert_eq!(at.is_file(), !own, "{own}: {}", ran.stdout);
        }
        assert!(!w.has(Part::Data), "{own}: {}", ran.stdout);
        assert!(!w.at("home/projects/shop-1/project.json").exists());
        assert!(!w.at("home/projects/shop-1/run/doze.pid").exists());
    }
}
