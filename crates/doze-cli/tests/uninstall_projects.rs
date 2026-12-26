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
