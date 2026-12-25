//! A container that a project with the same stack name made, whose folder is on a git branch without a doze.hcl: no other
//! project gets it, nor resets it, but by a person who says so at a terminal. Real daemons in a doze home of their own, and
//! a scripted engine that has the container's volume.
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

use std::path::PathBuf;
use two::{Said, Two};

const SHOP: &str = "stack = \"shop\"\n\ncontainer \"db\" {\n  image = \"postgres:18\"\n  volume \"data\" { path = \"/data\" }\n}\n";
const NONE: &str = r#"{"volumes": []}"#;
const ITS: &str = r#"{"volumes": [{"name": "shop-db-data", "bytes": 1, "anonymous": false, "labels": {"dev.doze.stack": "shop", "dev.doze.block": "db"}, "used_by": []}]}"#;

/// market made shop's db and has no doze.hcl now; shop has the same stack name.
fn scene() -> Two {
    assert!(two::ENGINE.contains(NONE));
    let two = Two::on(&two::ENGINE.replace(NONE, ITS));
    std::fs::write(two.config("shop"), SHOP).unwrap();
    let theirs = two.config("market");
    let key = doze_projects::StackKey::for_config(&two.0.home(), &theirs);
    doze_projects::update(key.dir(), |p| {
        p.config = theirs.to_string_lossy().into_owned();
        p.name = "shop".into();
    })
    .unwrap();
    std::fs::create_dir_all(key.dir().join("clusters/db")).unwrap();
    std::fs::rename(&theirs, theirs.with_file_name("README.md")).unwrap();
    two
}

fn note(two: &Two) -> PathBuf {
    two.0.home().join("held/shop-db.json")
}

#[test]
fn nobody_gets_it_without_a_person_who_says_so() {
    if !setup::sockets() {
        return;
    }
    let two = scene();
    for args in [&["up"][..], &["up", "-y"], &["up", "--json"]] {
        let Said(code, said) = two.doze("shop", args);
        assert_eq!(code, Some(9), "{args:?}: {said}");
        for words in [
            "/market has no doze.hcl now",
            "at a terminal",
            "another git branch",
        ] {
            assert!(said.contains(words), "{args:?}: {words}: {said}");
        }
    }
    let plan = two.ok("shop", &["up", "--dry-run"]);
    assert!(
        plan.contains("ask whose the container shop-db is"),
        "{plan}"
    );
    let Said(code, said) = two.doze("shop", &["reset", "db", "-y"]);
    assert_ne!(code, Some(0));
    assert!(said.contains("/market has no doze.hcl now"), "{said}");
    // The yes to a start or to a reset is not one to this.
    for args in [&["up", "-y"][..], &["reset", "db", "-y"]] {
        let Said(_, drawn) = two.typed("shop", args, "n");
        assert!(drawn.contains("take shop-db?"), "{args:?}: {drawn}");
        assert!(drawn.contains("nothing was changed"), "{args:?}: {drawn}");
    }
    assert!(!note(&two).exists(), "nothing was started, nor taken");
    assert!(!two.runs("shop"));
}

#[test]
fn a_yes_at_a_terminal_takes_it() {
    if !setup::sockets() {
        return;
    }
    let two = scene();
    let Said(_, drawn) = two.typed("shop", &["up"], "y");
    assert!(drawn.contains("take shop-db?"), "{drawn}");
    let noted = std::fs::read_to_string(note(&two)).unwrap();
    assert!(noted.contains("/shop\""), "{noted}");
    let Said(_, said) = two.doze("shop", &["up", "--dry-run"]);
    assert!(!said.contains("ask whose"), "{said}");
}
