//! What a backup says it leaves out, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::kept_tests::mount;
use super::reset_tests::*;
use serde_json::json;

/// 64 digits say nothing to anybody: it is named by where it is, with what keeps it.
#[test]
fn an_unnamed_volume_is_named_by_its_path_and_how_to_keep_it() {
    let s = Scratch::new("leftout");
    let p = planner(&s.0, DB);
    let left_out = |mounts: serde_json::Value| {
        let mut its = made(OURS, "shop-db", &ours());
        its["ok"]["container"]["request"]["mounts"] = mounts;
        its["ok"]["container"]["started_ms"] = 1.into();
        let unnamed = volume(DRAWN, json!({}), &[OURS]);
        let script = [
            always("container.inspect", &its),
            always("volume.list", &volumes(&[data(&[OURS]), unnamed])),
        ];
        let _fake = start(&s.0, &script);
        let data = p.data();
        assert_eq!(data.refused, "");
        let mut all = data.left_out.into_iter();
        all.find(|l| l.why.contains("no name")).unwrap()
    };
    let l = left_out(json!([mount(DRAWN, "/data")]));
    assert_eq!(l.what, "/data");
    // The block has a `data` already.
    assert!(
        l.why.contains("volume \"data-2\" { path = \"/data\" }"),
        "{}",
        l.why
    );
    assert!(l.why.contains("what is there now stays in the old one"));
    // An engine that does not say where.
    let l = left_out(json!([]));
    assert_eq!(l.what, "the unnamed volume a11a00000000");
}

/// Two unnamed ones are not told to take one name.
#[test]
fn each_unnamed_volume_is_told_a_name_of_its_own() {
    let p = planner(&Scratch::new("names").0, DB);
    let unnamed = [mount(DRAWN, "/a"), mount(OTHER, "/b")];
    let mut names = std::collections::BTreeSet::new();
    let mut why = |v| super::copied::no_name(v, &unnamed, &p.want, &mut names).why;
    assert!(why(DRAWN).contains("volume \"data\" { path = \"/a\" }"));
    assert!(why(OTHER).contains("volume \"data-2\" { path = \"/b\" }"));
}

/// The advice was followed: a volume with a name is there now, and it is not given again.
#[test]
fn an_unnamed_volume_whose_place_was_taken_is_the_old_one() {
    let p = planner(&Scratch::new("old").0, DB);
    let unnamed = [mount(DRAWN, "/var/lib/postgresql/data")];
    let l = super::copied::no_name(DRAWN, &unnamed, &p.want, &mut Default::default());
    assert_eq!(
        l.what,
        "the unnamed volume that was at /var/lib/postgresql/data"
    );
    assert!(!l.why.contains("volume \""), "{}", l.why);
    assert!(l.why.contains("mounted again once"), "{}", l.why);
}
