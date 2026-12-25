//! A project that uses a shared container no more: it is no reason to refuse another project anything, from the moment
//! its `doze up` or `doze down` comes back. Real daemons in a doze home of their own, and no containers engine.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;
#[allow(dead_code)]
#[path = "support/two.rs"]
mod two;

use std::time::{Duration, Instant};
use two::{Said, Two};

/// market has the container on the record, and the daemon that runs it has ended.
fn left_behind() -> Two {
    let two = Two::new();
    two.ok("market", &["up", "web"]);
    end_owner(&two);
    two
}

fn end_owner(two: &Two) {
    let key = doze_projects::shared::key(&two.0.home());
    let runs = || doze_projects::daemon_pid(&key).filter(|p| p.alive);
    if let Some(p) = runs() {
        doze_os::process::terminate(p.pid).unwrap();
    }
    let since = Instant::now();
    while runs().is_some() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The last `shared` taken out of market's doze.hcl.
fn without(two: &Two) {
    let hcl = "stack = \"market\"\n\napp \"web\" {\n  run = \"exec sleep 600\"\n}\n";
    std::fs::write(two.config("market"), hcl).unwrap();
}

#[test]
fn a_project_is_no_user_any_more_once_its_up_is_back() {
    if !setup::sockets() {
        return;
    }
    let two = left_behind();
    without(&two);
    two.refused("shop", "market", &["lint", "--to-start"]);
    two.ok("market", &["up", "web"]);
    two.ok("shop", &["lint", "--to-start"]);
    two.ok("shop", &["up", "web"]);
}

#[test]
fn a_project_is_no_user_any_more_once_its_down_is_back() {
    if !setup::sockets() {
        return;
    }
    let two = left_behind();
    without(&two);
    let plan = two.ok("market", &["down", "--dry-run"]);
    assert!(
        plan.contains("let go of the shared container postgres-18"),
        "{plan}"
    );
    two.refused("shop", "market", &["lint", "--to-start"]);
    two.ok("market", &["down"]);
    two.ok("shop", &["lint", "--to-start"]);
    // With nothing to let go of, nobody is started to hear it.
    end_owner(&two);
    two.ok("market", &["down"]);
    let key = doze_projects::shared::key(&two.0.home());
    assert!(doze_projects::daemon_pid(&key).is_none_or(|p| !p.alive));
}

/// A project that is down, and has the container in its doze.hcl, uses it.
#[test]
fn a_project_that_is_down_uses_it_as_before() {
    if !setup::sockets() {
        return;
    }
    let two = left_behind();
    two.ok("market", &["down"]);
    two.refused("shop", "market", &["lint", "--to-start"]);
}

/// Its folder is there and its doze.hcl is not: another git branch may bring it back, so nobody lets go of it but a
/// person who says so.
#[test]
fn a_project_with_no_doze_hcl_is_named_by_its_folder() {
    if !setup::sockets() {
        return;
    }
    let two = left_behind();
    two.ok("market", &["down"]);
    std::fs::remove_file(two.config("market")).unwrap();
    let folder = two.config("market").parent().unwrap().canonicalize();
    let no_file = format!(
        "market's folder {} has no doze.hcl now",
        folder.unwrap().display()
    );
    let said = two.refused("shop", "market", &["lint", "--to-start"]);
    assert!(said.contains(&no_file), "{said}");
    assert!(!said.contains("as market has them"), "{said}");
    // `-y` is a yes to deleting it, and says nothing of another project.
    let Said(code, said) = two.doze("shop", &["containers", "rm", "postgres-18", "-y"]);
    assert_ne!(code, Some(0));
    assert!(
        said.contains(&no_file) && said.contains("at a terminal"),
        "{said}"
    );
    let ask = ["containers", "rm", "postgres-18"];
    let Said(_, drawn) = two.typed("shop", &ask, "n");
    assert!(drawn.contains(&no_file), "{drawn}");
    assert!(drawn.contains("nothing was done"), "{drawn}");
    two.refused("shop", "market", &["lint", "--to-start"]);
}
