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

/// Its `data` was taken out of doze.hcl and is there still, with what was in it: a volume that is told to start empty has
/// another name.
#[test]
fn a_volume_that_is_there_from_before_is_not_told_to_start_empty() {
    let s = Scratch::new("before");
    let bare = DB.replace(
        "volume \"data\" { path = \"/var/lib/postgresql/data\" }",
        "",
    );
    let p = planner(&s.0, &bare);
    let mut its = made(OURS, "shop-db", &ours());
    its["ok"]["container"]["request"]["mounts"] = json!([mount(DRAWN, "/data")]);
    its["ok"]["container"]["started_ms"] = 1.into();
    let unnamed = volume(DRAWN, json!({}), &[OURS]);
    let _fake = start(
        &s.0,
        &[
            always("container.inspect", &its),
            always("volume.list", &volumes(&[data(&[]), unnamed])),
        ],
    );
    let all = p.data().left_out;
    let l = all.iter().find(|l| l.why.contains("no name")).unwrap();
    let way = "volume \"data-2\" { path = \"/data\" }";
    assert!(l.why.contains(way), "{}", l.why);
}

/// Its container is made again between the look at it and the one at its volumes: the new one is no other's.
#[test]
fn a_container_that_was_made_again_meanwhile_is_its_own() {
    let s = Scratch::new("again");
    let p = planner(&s.0, DB);
    let _fake = start(
        &s.0,
        &[
            on("container.inspect", &made(OURS, "shop-db", &ours())),
            always("container.inspect", &made(OTHER, "shop-db", &ours())),
            always("volume.list", &volumes(&[data(&[OTHER])])),
        ],
    );
    assert_eq!(p.data().refused, "");
}

/// A copy, or a restore, has its volumes open: that is no container for a person to remove.
#[test]
fn a_volume_that_doze_copies_is_not_told_to_be_let_go_of() {
    let s = Scratch::new("copies");
    let p = planner(&s.0, DB);
    let _fake = start(
        &s.0,
        &[
            on("container.inspect", &made(OURS, "shop-db", &ours())),
            always(
                "container.inspect",
                &made(OTHER, &doze_backup::helper("shop-db"), &json!({})),
            ),
            always("volume.list", &volumes(&[data(&[OURS, OTHER])])),
        ],
    );
    let why = p.data().refused;
    assert_eq!(why, crate::container::AT_WORK);
}

/// doze's own look into the volumes comes by itself after a first start that was cut short: it is waited for, and is not
/// taken for a copy that somebody asked for.
#[test]
fn doze_s_own_look_at_the_data_is_waited_for() {
    let s = Scratch::new("looks");
    let p = planner(&s.0, DB);
    let looks = json!({doze_backup::LOOKS: "true"});
    let helper = made(OTHER, &doze_backup::helper("shop-db"), &looks);
    let has_it = on("volume.list", &volumes(&[data(&[OURS, OTHER])]));
    let fake = start(
        &s.0,
        &[
            json!({"on": "container.inspect", "when": {"container": OTHER}, "repeat": true, "frames": [helper]})
                .to_string(),
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            has_it.clone(),
            has_it,
            always("volume.list", &volumes(&[data(&[OURS])])),
        ],
    );
    assert_eq!(p.reset_plan(&Default::default(), true).map(|_| ()), Ok(()));
    let looked = fake.ops().iter().filter(|o| *o == "volume.list").count();
    assert_eq!(looked, 3, "looked at again until it had let go");
}

/// A helper that went between the look at the volumes and the one at it is nobody that a person has to remove.
#[test]
fn what_let_go_meanwhile_is_not_in_the_way() {
    let s = Scratch::new("went");
    let p = planner(&s.0, DB);
    let gone = fault("not-found", "no such container");
    let _fake = start(
        &s.0,
        &[
            json!({"on": "container.inspect", "when": {"container": OTHER}, "repeat": true, "frames": [gone]})
                .to_string(),
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            on("volume.list", &volumes(&[data(&[OURS, OTHER])])),
            always("volume.list", &volumes(&[data(&[OURS])])),
        ],
    );
    assert_eq!(p.reset_plan(&Default::default(), true).map(|_| ()), Ok(()));
}

/// Nothing is asked of the engine for a reset while this daemon looks into the volumes.
#[test]
fn a_reset_waits_for_a_look_that_is_under_way() {
    let s = Scratch::new("look-first");
    let p = planner(&s.0, DB);
    let fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            on("volume.list", &volumes(&[data(&[OURS])])),
            always("volume.list", &volumes(&[])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    );
    let look = crate::lock(&p.looks);
    let its = p.clone();
    let reset = std::thread::spawn(move || {
        its.reset(&Default::default(), true, &mut |_| Ok(()))
            .map(|_| ())
            .map_err(|e| format!("{e:?}"))
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(fake.ops(), [""; 0]);
    drop(look);
    assert_eq!(reset.join().unwrap(), Ok(()));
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
