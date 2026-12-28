//! More than one state folder may hold what a project had. A person hears of each, and says which.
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
use std::path::PathBuf;

/// A project that was renamed, whose old folder holds files or only `notes`, and the files of a stack of its name whose folder
/// is gone. Where it is now, and the two.
fn two(notes: bool) -> (World, PathBuf, StackKey, StackKey) {
    let w = World::new();
    let old = w.ran(&w.project("a"), true, notes);
    let here = w.at("b");
    std::fs::rename(w.at("a"), &here).unwrap();
    let gone = StackKey::new(w.sb.home().join("projects/gone-12345678"));
    has(&gone, false);
    doze_projects::update(gone.dir(), |p| {
        let config = w.at("no-such/doze.hcl");
        p.config = config.to_string_lossy().into_owned();
        p.name = "shop".into();
    })
    .unwrap();
    (w, here, old, gone)
}

/// The one with files comes first, whatever is known of the other.
#[test]
fn files_are_not_left_or_forgotten_for_notes() {
    if !setup::sockets() {
        return;
    }
    let (w, here, old, gone) = two(true);
    let asked = w.run(&here, APP);
    assert_eq!(asked.code, 9, "{}", asked.stdout);
    assert!(asked.stdout.contains(&gone.slug()), "{}", asked.stdout);
    let empty = w.ok(&here, &["-y", "up", "--start-empty"]);
    for left in [&old, &gone] {
        assert!(empty.stderr.contains(&left.slug()), "{}", empty.stderr);
        assert!(left.dir().exists());
    }
    w.ok(&here, &["down"]);
    let again = w.ok(&here, APP);
    assert!(again.stdout.contains(&gone.slug()), "{}", again.stdout);
    w.ok(&here, &["down"]);
    // Said twice it goes nowhere else.
    for _ in 0..2 {
        w.ok(&here, &["-y", "up", "--take-data"]);
        w.ok(&here, &["down"]);
        assert!(holds(&w.key(&here), false) && !gone.dir().exists());
        assert!(holds(&old, true));
    }
}

fn take(of: &StackKey) -> String {
    format!("--take-data={}", of.slug())
}

/// Of two with files none is picked.
#[test]
fn of_two_with_files_a_person_says_which() {
    if !setup::sockets() {
        return;
    }
    let (w, here, old, gone) = two(false);
    let new = w.key(&here);
    for args in [APP, &["run", "--", "true"], &["up", "--take-data"]] {
        let ran = w.run(&here, args);
        let said = format!("{}{}", ran.stdout, ran.stderr);
        assert_ne!(ran.code, 0, "{args:?}: {said}");
        for one in [&old, &gone] {
            let command = format!("doze up {}", take(one));
            assert!(said.contains(&command), "{args:?}: {said}");
            assert!(holds(one, false), "{args:?}: {said}");
        }
        assert!(!serves(&new) && !holds(&new, false), "{args:?}");
    }
    let v: serde_json::Value = serde_json::from_str(&w.run(&here, APP).stdout).unwrap();
    let others = v["error"]["old_folder"]["others"].as_array().unwrap();
    assert!(others[0].as_str().unwrap().contains(&gone.slug()), "{v}");
    let no = w.run(&here, &["up", "--take-data=nothing"]);
    assert_ne!(no.code, 0);
    assert!(no.stderr.contains(&take(&gone)), "{}", no.stderr);

    let asked = w.asked(&here, &["up"], "y");
    assert_eq!(asked.code, 0, "{}", asked.stderr);
    w.ok(&here, &["down"]);
    let left = w.ok(&here, APP);
    for one in [&old, &gone] {
        assert!(asked.stderr.contains(&one.slug()), "{}", asked.stderr);
        assert!(left.stdout.contains(&take(one)), "{}", left.stdout);
        assert!(holds(one, false) && !holds(&new, false));
    }
    w.ok(&here, &["down"]);
}

/// The commands that are named go there and back.
#[test]
fn each_of_two_with_files_can_be_had_and_given_back() {
    if !setup::sockets() {
        return;
    }
    let (w, here, old, gone) = two(false);
    let new = w.key(&here);
    for (one, other) in [(&gone, &old), (&old, &gone)] {
        // As a shell completes a folder's name, with a slash.
        w.ok(&here, &["up", &format!("{}/", take(one))]);
        w.ok(&here, &["down"]);
        assert!(holds(&new, false) && !one.dir().exists() && holds(other, false));
        // The one is given back before the other is taken.
        let refused = w.run(&here, &["up", &take(other)]);
        assert_ne!(refused.code, 0, "{}", refused.stderr);
        assert!(
            refused.stderr.contains("--give-data-back"),
            "{}",
            refused.stderr
        );
        assert!(refused.stderr.contains(&take(other)), "{}", refused.stderr);
        w.ok(&here, &["up", "--give-data-back"]);
        w.ok(&here, &["down"]);
        assert!(holds(one, false) && holds(other, false) && !holds(&new, false));
    }
}
