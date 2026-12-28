//! A record says where its project was by a path, and paths lead elsewhere later: a link that is pointed to another checkout,
//! another folder in the old place. Whose data it is is a question for a person then, and never doze's to say.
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
use std::os::unix::fs::symlink;
use std::path::Path;

const STARTS: [&[&str]; 4] = [APP, &["up"], &["run", "--", "true"], &["wake", "notes"]];

fn relink(link: &Path, to: &Path) {
    let _ = std::fs::remove_file(link);
    symlink(to, link).unwrap();
}

/// Whatever starts the stack in `other` asks about the data under `old`, which is another's, and takes none of it.
fn asks_and_leaves(w: &World, other: &Path, old: &StackKey, notes: bool, case: &str) {
    let new = w.key(other);
    for args in STARTS {
        let ran = w.run(other, args);
        let said = format!("{}{}", ran.stdout, ran.stderr);
        assert_eq!(ran.code, 9, "{case}, {args:?}: {said}");
        assert!(
            said.contains("another folder then"),
            "{case}, {args:?}: {said}"
        );
        assert!(holds(old, notes) && !holds(&new, notes), "{case}, {args:?}");
        assert!(!serves(&new), "{case}, {args:?}");
    }
    let v: serde_json::Value = serde_json::from_str(&w.run(other, APP).stdout).unwrap();
    assert_eq!(v["error"]["old_folder"]["sure"], false, "{case}: {v}");
    let whose = old.slug();
    let (whose, _) = whose.rsplit_once('-').unwrap();
    // One of the same name as the path says nothing.
    let path = Path::new(v["error"]["old_folder"]["folder"].as_str().unwrap());
    let named = path.file_name().unwrap() != whose;
    let expected = if named {
        whose.into()
    } else {
        serde_json::Value::Null
    };
    assert_eq!(v["error"]["old_folder"]["led_to"], expected, "{case}: {v}");
    assert_eq!(v["error"]["fix"], "doze up --start-empty", "{case}: {v}");
    w.ok(other, &["up", "--start-empty"]);
    w.ok(other, &["down"]);
    w.ok(other, APP);
    w.ok(other, &["down"]);
    assert!(holds(old, notes) && !holds(&new, notes), "{case}");
}

/// `current -> v1`, then `current -> v2`.
#[test]
fn a_link_that_points_to_another_checkout_takes_no_data_along() {
    if !setup::sockets() {
        return;
    }
    for (id, notes) in [(true, false), (false, false), (true, true), (false, true)] {
        let case = format!("id {id}, notes {notes}");
        let w = World::new();
        let (v1, v2, current) = (w.project("v1"), w.project("v2"), w.at("current"));
        relink(&current, &v1);
        let old = w.ran(&current, id, notes);
        relink(&current, &v2);
        asks_and_leaves(&w, &v2, &old, notes, &case);
        w.ok(&v1, APP);
        assert!(serves(&w.key(&v1)) && holds(&w.key(&v1), notes), "{case}");
        w.ok(&v1, &["down"]);
    }
}

/// The checkout is renamed, and a link to another one is put in its old place.
#[test]
fn a_link_in_the_old_place_of_a_checkout_takes_no_data_along() {
    if !setup::sockets() {
        return;
    }
    for id in [true, false] {
        let case = format!("id {id}");
        let w = World::new();
        let (shop, other) = (w.project("shop"), w.project("shop-feature"));
        let old = w.ran(&shop, id, false);
        let main = w.at("shop-main");
        std::fs::rename(&shop, &main).unwrap();
        relink(&shop, &other);
        asks_and_leaves(&w, &other, &old, false, &case);
        // Whose it is is asked, and can have it.
        whose_it_is_can_have_it(&w, &main, &old, id);
        w.ok(&main, &["up", "--take-data"]);
        w.ok(&main, &["down"]);
        assert!(holds(&w.key(&main), false), "{case}");
    }
}

/// What runs from the one is not the other's: not to stop, nor to show.
#[test]
fn a_stack_that_runs_is_not_the_other_checkouts() {
    if !setup::sockets() {
        return;
    }
    for id in [true, false] {
        let w = World::new();
        let (v1, v2, current) = (w.project("v1"), w.project("v2"), w.at("current"));
        relink(&current, &v1);
        w.ok(&current, APP);
        let old = w.key(&v1);
        if !id {
            doze_projects::update(old.dir(), |p| p.extra.clear()).unwrap();
        }
        relink(&current, &v2);
        let status = w.run(&v2, &["--json", "status"]);
        assert!(!status.stdout.contains("\"awake\""), "{}", status.stdout);
        w.run(&v2, &["down"]);
        assert!(serves(&old), "id {id}: it was stopped");
    }
}

/// Another config in the folder has a place of its own, which is in doze's home.
#[test]
fn another_stack_of_the_folder_keeps_its_own() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    let shop = w.project("shop");
    let own = StackKey::new(w.sb.home().join("projects/shop-test"));
    let place = format!("data_dir = \"{}\"", own.dir().display());
    w.write(&shop.join("test.hcl"), &place);
    let test = ["-c", "test.hcl"];
    for args in [APP, &["down"]] {
        w.ok(&shop, &[&test, args].concat());
    }
    has(&own, false);
    w.ok(&shop, APP);
    assert!(holds(&own, false) && !holds(&w.key(&shop), false));
    w.ok(&shop, &["down"]);
    w.ok(&shop, &[&test[..], &["down"]].concat());
}

/// A record without a path, or with one from wherever somebody stood, is not of whoever stands there now.
#[test]
fn a_record_that_names_no_folder_names_nobody() {
    if !setup::sockets() {
        return;
    }
    for config in ["", "doze.hcl", "./doze.hcl"] {
        let w = World::new();
        let shop = w.project("shop");
        let slug = doze_projects::legacy::legacy_slugs(&shop).pop().unwrap();
        for name in [slug.as_str(), "other-12345678"] {
            let other = StackKey::new(w.sb.home().join("projects").join(name));
            has(&other, false);
            doze_projects::update(other.dir(), |p| p.config = config.into()).unwrap();
        }
        // The daemon and the program stand in the folder.
        let doze = |args: &[&str]| {
            let mut doze = std::process::Command::new(w.sb.program());
            let out = doze.args(args).current_dir(&shop).output().unwrap();
            assert!(out.status.success(), "{config:?}, {args:?}: {out:?}");
        };
        doze(&["-c", shop.to_str().unwrap(), "up"]);
        doze(&["down"]);
        assert!(!holds(&w.key(&shop), false), "{config:?}");
        for name in [slug.as_str(), "other-12345678"] {
            let other = StackKey::new(w.sb.home().join("projects").join(name));
            assert!(holds(&other, false), "{config:?}: {name}");
        }
    }
}

/// The one that was renamed. `id`: which folder it was is known, and it is that one for certain.
fn whose_it_is_can_have_it(w: &World, main: &Path, old: &StackKey, id: bool) {
    let state = old.slug();
    if id {
        assert_eq!(w.run(main, APP).code, 9);
        return;
    }
    let asked = w.asked(main, &["up"], "n");
    assert!(asked.stderr.contains(&state), "{}", asked.stderr);
    assert!(asked.stderr.contains("leads to"), "{}", asked.stderr);
    assert!(!serves(&w.key(main)), "{}", asked.stderr);
    // With nobody there it says where the data is.
    let ran = w.ok(main, APP);
    assert!(ran.stdout.contains(&state), "{}", ran.stdout);
    w.ok(main, &["down"]);
}

/// The other checkout is started by the old path, which is a link now: its spelling gives the very name of the folder that
/// the first one had.
#[test]
fn a_start_through_the_link_takes_no_data_along() {
    if !setup::sockets() {
        return;
    }
    for (id, notes) in [(true, false), (false, false), (true, true), (false, true)] {
        let case = format!("id {id}, notes {notes}");
        let w = World::new();
        let (shop, other) = (w.project("shop"), w.project("shop-feature"));
        let old = w.ran(&shop, id, notes);
        let main = w.at("shop-main");
        std::fs::rename(&shop, &main).unwrap();
        relink(&shop, &other);
        asks_and_leaves(&w, &shop, &old, notes, &case);
        if !notes {
            whose_it_is_can_have_it(&w, &main, &old, id);
            w.ok(&main, &["up", "--take-data"]);
            w.ok(&main, &["down"]);
            assert!(holds(&w.key(&main), notes), "{case}");
        }
    }
}

/// And what the first one runs is neither shown nor stopped there.
#[test]
fn a_stack_that_runs_is_not_the_one_behind_the_link() {
    if !setup::sockets() {
        return;
    }
    for id in [true, false] {
        let w = World::new();
        let (shop, other) = (w.project("shop"), w.project("shop-feature"));
        w.ok(&shop, APP);
        let old = w.key(&shop);
        if !id {
            doze_projects::update(old.dir(), |p| p.extra.clear()).unwrap();
        }
        std::fs::rename(&shop, w.at("shop-main")).unwrap();
        relink(&shop, &other);
        let status = w.run(&shop, &["--json", "status"]);
        assert!(!status.stdout.contains("\"awake\""), "{}", status.stdout);
        w.run(&shop, &["down"]);
        assert!(serves(&old), "id {id}: it was stopped");
    }
}

/// The price of it: an old folder that was named after a link to this very project is asked about, once.
#[test]
fn a_folder_that_was_named_after_a_link_is_asked_about_once() {
    if !setup::sockets() {
        return;
    }
    for flag in ["--take-data", "--start-empty"] {
        let w = World::new();
        let (shop, link) = (w.project("shop"), w.at("link"));
        relink(&link, &shop);
        let slug = doze_projects::legacy::legacy_slugs(&link.join("doze.hcl")).remove(0);
        let old = StackKey::new(w.sb.home().join("projects").join(slug));
        has(&old, false);
        doze_projects::update(old.dir(), |p| {
            p.config = link.join("doze.hcl").to_string_lossy().into_owned();
            p.name = "shop".into();
        })
        .unwrap();
        assert_eq!(w.run(&link, APP).code, 9);
        for args in [&["up", flag][..], &["down"], APP, &["down"]] {
            w.ok(&link, args);
        }
        assert_eq!(holds(&w.key(&shop), false), flag == "--take-data");
        assert_eq!(holds(&old, false), flag == "--start-empty");
    }
}
