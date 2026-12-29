//! A project's folder is renamed, and a new clone takes its old place and runs first: it has the state folder then, which is
//! named after the path. The renamed one is told so before it starts with nothing, and a person decides.
//!
//! | the clone in the old place  | the renamed one starts | `--take-data` there          | the clone after that |
//! |-----------------------------|------------------------|------------------------------|----------------------|
//! | did not run                 | asked: it was this one | takes it                     | starts empty         |
//! | runs                        | asked: it is used      | refused, nothing is stopped  | goes on              |
//! | ran                         | asked: it is used      | takes it                     | asked in its turn    |
//! | was deleted and made again  | asked: it is used      | takes it                     | starts empty         |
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

use checkouts::{APP, World, holds, serves};
use doze_projects::StackKey;
use std::path::PathBuf;

/// `visits`, which has data, is `guests` now, and there is a new `visits`. The three: both folders, and the state folder.
fn renamed_and_cloned() -> (World, PathBuf, PathBuf, StackKey) {
    let w = World::new();
    let visits = w.project("visits");
    let state = w.ran(&visits, true, false);
    let guests = w.at("guests");
    std::fs::rename(&visits, &guests).unwrap();
    w.project("visits");
    (w, visits, guests, state)
}

/// Whatever starts it, it does not start, and is told where its data is and who has it.
fn is_told(w: &World, here: &std::path::Path, was_in: &std::path::Path, state: &StackKey) {
    for args in [APP, &["up"], &["run", "--", "true"], &["wake", "notes"]] {
        let ran = w.run(here, args);
        let said = format!("{}{}", ran.stdout, ran.stderr);
        assert_eq!(ran.code, 9, "{args:?}: {said}");
        for word in ["uses it", was_in.to_str().unwrap()] {
            assert!(said.replace('\n', " ").contains(word), "{args:?}: {said}");
        }
        assert!(!serves(&w.key(here)) && holds(state, false), "{args:?}");
    }
    let v: serde_json::Value = serde_json::from_str(&w.run(here, APP).stdout).unwrap();
    assert_eq!(v["error"]["old_folder"]["sure"], false, "{v}");
    assert_eq!(v["error"]["old_folder"]["used"], true, "{v}");
}

#[test]
fn data_that_a_clone_uses_is_said_and_stays_with_it_until_a_person_says() {
    if !setup::sockets() {
        return;
    }
    let (w, visits, guests, state) = renamed_and_cloned();
    w.ok(&visits, APP);
    is_told(&w, &guests, &visits, &state);
    // It runs: not from under it.
    let refused = w.run(&guests, &["up", "--take-data"]);
    assert_ne!(refused.code, 0, "{}", refused.stderr);
    assert!(
        refused.stderr.contains("doze down in"),
        "{}",
        refused.stderr
    );
    assert!(serves(&state) && holds(&state, false));
    // Enter changes nothing, and takes nothing.
    let enter = w.asked(&guests, &["up"], "");
    assert!(
        enter.stdout.contains("nothing was changed"),
        "{}",
        enter.stdout
    );
    assert!(serves(&state) && holds(&state, false) && !serves(&w.key(&guests)));

    w.ok(&visits, &["down"]);
    is_told(&w, &guests, &visits, &state);
    w.ok(&guests, &["up", "--take-data"]);
    w.ok(&guests, &["down"]);
    let new = w.key(&guests);
    assert!(holds(&new, false) && !state.dir().exists());
    // The clone ran with it too.
    is_told(&w, &visits, &guests, &new);
    w.ok(&guests, &["up", "--give-data-back"]);
    w.ok(&guests, &["down"]);
    assert!(holds(&state, false) && !holds(&new, false));
    // As it was: the clone has it, and nobody asks.
    w.ok(&visits, APP);
    w.ok(&visits, &["down"]);
}

/// A person who said no is not asked again, nor told at each start.
#[test]
fn started_without_it_that_is_that() {
    if !setup::sockets() {
        return;
    }
    let (w, visits, guests, state) = renamed_and_cloned();
    w.ok(&visits, APP);
    let empty = w.asked(&guests, &["up"], "y");
    assert_eq!(empty.code, 0, "{}", empty.stderr);
    assert!(empty.stderr.contains(&state.slug()), "{}", empty.stderr);
    w.ok(&guests, &["down"]);
    let again = w.ok(&guests, &["up"]);
    assert!(!again.stderr.contains(&state.slug()), "{}", again.stderr);
    w.ok(&guests, &["down"]);
    assert!(serves(&state) && holds(&state, false));
}

/// A checkout that a script deletes and makes again goes on with what is under its path, and nobody is asked. The renamed one
/// is known all the same.
#[test]
fn a_folder_made_again_in_its_place_is_never_asked() {
    if !setup::sockets() {
        return;
    }
    let (w, visits, guests, state) = renamed_and_cloned();
    for _ in 0..3 {
        std::fs::remove_dir_all(&visits).unwrap();
        w.project("visits");
        for args in [APP, &["down"]] {
            let ran = w.ok(&visits, args);
            assert!(!ran.stderr.contains("before"), "{}", ran.stderr);
        }
        assert!(holds(&state, false));
    }
    is_told(&w, &guests, &visits, &state);
    std::fs::remove_dir_all(&visits).unwrap();
    w.project("visits");
    w.ok(&guests, &["up", "--take-data"]);
    w.ok(&guests, &["down"]);
    assert!(holds(&w.key(&guests), false));
    // A new clone never had anything.
    let ran = w.ok(&visits, APP);
    assert!(!ran.stderr.contains("--take-data"), "{}", ran.stderr);
    w.ok(&visits, &["down"]);
}

/// The clone did not run: the data is the renamed one's, as it always was.
#[test]
fn before_the_clone_runs_the_data_is_the_renamed_ones() {
    if !setup::sockets() {
        return;
    }
    let (w, visits, guests, state) = renamed_and_cloned();
    let asked = w.run(&guests, APP);
    let v: serde_json::Value = serde_json::from_str(&asked.stdout).unwrap();
    assert_eq!(v["error"]["old_folder"]["sure"], true, "{v}");
    w.ok(&guests, &["up", "--take-data"]);
    w.ok(&visits, APP);
    assert!(!holds(&state, false) && holds(&w.key(&guests), false));
    w.ok(&guests, &["down"]);
    w.ok(&visits, &["down"]);
}
