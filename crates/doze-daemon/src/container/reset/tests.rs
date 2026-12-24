//! What a reset deletes and leaves, by the kind of mount and who made it: the module doc's table, row by row, with no
//! engine.
#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const OURS: &str = "5ea7000000000000000000000000000000000000000000000000000000000000";
const OTHER: &str = "07be000000000000000000000000000000000000000000000000000000000000";
const DRAWN: &str = "a11a000000000000000000000000000000000000000000000000000000000000";

/// The block `db` of `blocks` (the text after the stack's name), its files in `/w`.
fn want(blocks: &str) -> Want {
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), "/nowhere/home".to_owned())]);
    let src = format!("stack = \"shop\"\n{blocks}");
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(&src, "/w/doze.hcl", o, false)
    })
    .unwrap();
    let i = cfg.instance("db").unwrap().clone();
    let p = super::super::ContainerPlanner::new(&cfg, &i, "doze".into()).unwrap();
    p.want().clone()
}

/// `db` with a volume `data` and whatever `more` adds.
fn with(more: &str) -> Want {
    want(&format!(
        "container \"db\" {{\n  image = \"postgres:17\"\n  volume \"data\" {{ path = \"/data\" }}\n{more}\n}}"
    ))
}

fn container(labels: &Value, mounts: &Value) -> ContainerView {
    serde_json::from_value(json!({"id": OURS, "name": "shop-db", "image": "postgres:17", "image_digest":
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "running",
        "created_ms": 1, "request": {"labels": labels, "mounts": mounts}, "sleep": {"rule": "never"}}))
    .unwrap()
}

fn volume(name: &str, labels: &Value, used_by: &[&str]) -> VolumeView {
    serde_json::from_value(json!({"name": name, "bytes": 7, "used_by": used_by,
        "anonymous": name == DRAWN, "labels": labels}))
    .unwrap()
}

fn labels(stack: &str, block: &str) -> Value {
    json!({STACK_LABEL: stack, BLOCK_LABEL: block})
}

/// Its own container, which mounts the unnamed volume.
fn own() -> ContainerView {
    let drawn = json!([{"Volume": {"name": DRAWN, "target": "/drawn", "read_only": false, "nocopy": false, "subpath": null}}]);
    container(&labels("shop", "db"), &drawn)
}

/// The sorting of one container (or none) and `all` volumes, no stack name of the note being another project's.
fn sort(
    want: &Want,
    c: Option<&ContainerView>,
    all: &[VolumeView],
    owed: &Owed,
) -> Result<Found, Refusal> {
    super::sort(want, &has(c, all), owed)
}

fn has(c: Option<&ContainerView>, all: &[VolumeView]) -> Has {
    Has {
        containers: c.cloned().into_iter().collect(),
        volumes: all.to_vec(),
        ..Has::default()
    }
}

fn names(all: &[ResetItemView]) -> Vec<(&str, &str)> {
    all.iter()
        .map(|i| (i.name.as_str(), i.why.as_str()))
        .collect()
}

#[test]
fn a_named_volume_goes_only_when_its_labels_say_this_block_made_it() {
    let rows = [
        (labels("shop", "db"), None),
        // Made before volumes said their block: the stack's, and no other block names it.
        (json!({STACK_LABEL: "shop"}), None),
        (json!({}), Some("not made by doze")),
        (json!({BLOCK_LABEL: "db"}), Some("not made by doze")),
        (labels("market", "db"), Some("the stack market made it")),
        (labels("shop", "search"), Some("made for search")),
    ];
    for (labels, left) in rows {
        let v = volume("shop-db-data", &labels, &[OURS]);
        let got = sort(&with(""), Some(&own()), &[v], &Owed::default()).unwrap();
        match left {
            None => {
                assert_eq!(got.owed.volumes, ["shop-db-data"], "{labels}");
                assert!(got.leaves.is_empty() && got.empty, "{labels}");
            }
            Some(why) => {
                assert_eq!(names(&got.leaves), [("shop-db-data", why)], "{labels}");
                assert!(got.owed.volumes.is_empty(), "{labels}");
                assert!(!got.empty, "said empty on data it left: {labels}");
            }
        }
    }
}

/// A volume the block made and no longer names is its data all the same: left alone it would come back, old rows and
/// all, when the name did. One of the stack alone, or of another block, is not known to be its.
#[test]
fn a_volume_doze_hcl_no_longer_names_goes_and_is_said_to() {
    let all = [
        volume("shop-db-data", &labels("shop", "db"), &[OURS]),
        volume("shop-db-old", &labels("shop", "db"), &[]),
        volume("shop-db-older", &json!({STACK_LABEL: "shop"}), &[]),
        volume("shop-search-data", &labels("shop", "search"), &[]),
        volume("market-db-old", &labels("market", "db"), &[]),
    ];
    let got = sort(&with(""), Some(&own()), &all, &Owed::default()).unwrap();
    assert_eq!(
        names(&got.deletes),
        [
            ("shop-db", ""),
            ("shop-db-data", ""),
            ("shop-db-old", "doze.hcl no longer names it"),
        ]
    );
    assert_eq!(got.owed.volumes, ["shop-db-data", "shop-db-old"]);
    // It may be db's, but only its name says so: left, and not in silence.
    let why = "it does not say which block it was made for, and doze.hcl names it nowhere";
    assert_eq!(names(&got.leaves), [("shop-db-older", why)]);
}

/// `a-b` with `c` and `a` with `b-c` make one name: with no block on the volume, neither may take it.
#[test]
fn a_volume_two_blocks_spell_the_same_is_left_unless_it_says_whose_it_is() {
    let two = want(
        "container \"db\" {\n image = \"a\"\n volume \"x-data\" { path = \"/d\" }\n}\ncontainer \"db-x\" {\n image = \"a\"\n volume \"data\" { path = \"/d\" }\n}",
    );
    let old = volume("shop-db-x-data", &json!({STACK_LABEL: "shop"}), &[]);
    let got = sort(&two, None, &[old], &Owed::default()).unwrap();
    assert_eq!(
        names(&got.leaves),
        [("shop-db-x-data", "db-x names it too")]
    );
    let said = volume("shop-db-x-data", &labels("shop", "db"), &[]);
    let got = sort(&two, None, &[said], &Owed::default()).unwrap();
    assert_eq!(got.owed.volumes, ["shop-db-x-data"]);
}

#[test]
fn a_folder_of_this_machine_is_always_left() {
    let seed = "mount {\n source = \"./seed\"\n path = \"/seed\"\n read_only = true\n}";
    let v = || volume("shop-db-data", &labels("shop", "db"), &[OURS]);
    let got = sort(&with(seed), Some(&own()), &[v()], &Owed::default()).unwrap();
    assert_eq!(got.leaves.len(), 1);
    assert_eq!(got.leaves.first().unwrap().what, "folder");
    assert_eq!(got.leaves.first().unwrap().why, "a folder of this machine");
    assert!(got.empty);
    // One it writes to, beside its volume: old data may be in it.
    let more = "mount {\n source = \"./more\"\n path = \"/more\"\n}";
    let got = sort(&with(more), Some(&own()), &[v()], &Owed::default()).unwrap();
    assert_eq!(got.owed.volumes, ["shop-db-data"]);
    assert!(!got.empty, "said empty with a folder it writes to left");
    // All it writes to is a folder: it does not start empty, and is not said to.
    let only = want(
        "container \"db\" {\n image = \"a\"\n mount {\n source = \"./data\"\n path = \"/data\"\n }\n}",
    );
    let got = sort(&only, Some(&own()), &[], &Owed::default()).unwrap();
    assert!(!got.empty);
    assert_eq!(names(&got.deletes), [("shop-db", "")]);
}

#[test]
fn an_unnamed_volume_goes_with_its_container_unless_another_mounts_it() {
    let sorted = |used: &[&str]| {
        let v = volume(DRAWN, &json!({}), used);
        sort(&with(""), Some(&own()), &[v], &Owed::default()).unwrap()
    };
    assert_eq!(sorted(&[OURS]).owed.volumes, [DRAWN]);
    let shared = sorted(&[OURS, OTHER]);
    assert!(shared.owed.volumes.is_empty());
    assert_eq!(
        names(&shared.leaves),
        [(DRAWN, "another container mounts it")]
    );
    // One of a container that is not this block's is none of its business.
    let v = volume(DRAWN, &json!({}), &[OTHER]);
    let got = sort(&with(""), None, &[v], &Owed::default()).unwrap();
    assert!(got.leaves.is_empty() && got.deletes.is_empty());
}

#[test]
fn a_volume_in_use_elsewhere_or_a_container_of_another_maker_refuses_the_whole_reset() {
    let v = || volume("shop-db-data", &labels("shop", "db"), &[OURS, OTHER]);
    assert_eq!(
        sort(&with(""), Some(&own()), &[v()], &Owed::default()),
        Err(Refusal::InUse {
            volume: "shop-db-data".into(),
            by: OTHER.into()
        })
    );
    for foreign in [json!({}), labels("market", "db"), labels("shop", "search")] {
        let c = container(&foreign, &json!([]));
        assert_eq!(
            sort(&with(""), Some(&c), &[], &Owed::default()),
            Err(Refusal::NotOurs("shop-db".into())),
            "{foreign}"
        );
    }
}

/// The container went before the reset was cut short: the note alone says which unnamed volume was its, and a name in
/// the note is no proof by itself.
#[test]
fn a_reset_taken_up_again_deletes_what_the_note_names_and_is_still_the_blocks() {
    let owed = Owed {
        volumes: vec![DRAWN.into(), "shop-db-old".into(), "shop-db-data".into()],
        stacks: vec!["shop".into()],
        ..Owed::folder()
    };
    let all = [
        volume(DRAWN, &json!({}), &[]),
        volume("shop-db-old", &labels("shop", "db"), &[]),
        volume("shop-db-data", &labels("market", "db"), &[]),
    ];
    let got = sort(&with(""), None, &all, &owed).unwrap();
    let mut volumes = got.owed.volumes.clone();
    volumes.sort();
    assert_eq!(volumes, [DRAWN, "shop-db-old"]);
    assert_eq!(
        names(&got.leaves),
        [("shop-db-data", "the stack market made it")]
    );
    // The block writes to the other's volume, whose data stays.
    assert!(!got.empty);
}

/// The reset was cut short, and the stack has another name since: what the note names is judged by the name it was made
/// under. What is there and is not deleted is said, whatever keeps it.
#[test]
fn a_note_made_under_another_stack_name_is_judged_by_that_name() {
    let renamed = Want {
        stack: "store".into(),
        container: "store-db".into(),
        volumes: vec!["store-db-data".into()],
        ..with("")
    };
    let owed = Owed {
        containers: vec!["shop-db".into()],
        volumes: vec!["shop-db-data".into(), "shop-db-old".into()],
        stacks: vec!["shop".into()],
        ..Owed::folder()
    };
    // One from before volumes said their block: the note is the proof that it was judged db's.
    let all = [
        volume("shop-db-data", &labels("shop", "db"), &[OURS]),
        volume("shop-db-old", &json!({STACK_LABEL: "shop"}), &[]),
    ];
    let got = sort(&renamed, Some(&own()), &all, &owed).unwrap();
    let gone: Vec<&str> = got.deletes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(gone, ["shop-db", "shop-db-data", "shop-db-old"]);
    assert!(got.leaves.is_empty() && got.empty);
    assert_eq!(got.owed.stacks, ["store", "shop"], "what goes on by both");

    // Another project has the name now: all of it is left and said.
    let taken = Has {
        elsewhere: BTreeMap::from([("shop".to_owned(), "the project in /b has it".to_owned())]),
        ..has(Some(&own()), &all)
    };
    let got = super::sort(&renamed, &taken, &owed).unwrap();
    let why = "the project in /b has it";
    assert!(got.deletes.is_empty() && got.containers.is_empty());
    assert_eq!(
        names(&got.leaves),
        [
            ("shop-db", why),
            ("shop-db-data", why),
            ("shop-db-old", why)
        ]
    );

    // Not made by db under any name the note knows: a name in the note is no proof.
    for (labels, why) in [
        (json!({}), "not made by doze"),
        (labels("market", "db"), "the stack market made it"),
        (labels("shop", "search"), "made for search"),
    ] {
        let all = [volume("shop-db-old", &labels, &[])];
        let c = container(&labels, &json!([]));
        let got = sort(&renamed, Some(&c), &all, &owed).unwrap();
        assert!(got.deletes.is_empty(), "{labels}");
        assert_eq!(names(&got.leaves), [("shop-db", why), ("shop-db-old", why)]);
    }
}

/// What was made and never ran holds nothing of anyone's. Anything else a person is asked about: a volume that was there
/// before, a container that ran once, one that is gone and may have run.
#[test]
fn only_what_was_made_here_and_never_ran_is_fresh() {
    let made = BTreeSet::from(["shop-db-data".to_owned()]);
    let all = [
        volume("shop-db-data", &labels("shop", "db"), &[OURS]),
        volume("shop-db-old", &labels("shop", "db"), &[]),
        volume(DRAWN, &json!({}), &[OURS]),
    ];
    let new = ContainerView {
        phase: ContainerPhase::Created,
        ..own()
    };
    let fresh = |c: Option<&ContainerView>, made: &BTreeSet<String>, making: bool| {
        never_ran(&with(""), &has(c, &all), made, making)
    };
    assert_eq!(
        fresh(Some(&new), &made, false),
        ["shop-db", DRAWN, "shop-db-data"]
    );
    assert_eq!(
        fresh(Some(&new), &BTreeSet::new(), false),
        ["shop-db", DRAWN]
    );
    assert_eq!(fresh(None, &made, true), ["shop-db-data"]);
    let none: [&str; 0] = [];
    assert_eq!(fresh(None, &made, false), none);
    let ran = ContainerView {
        started_ms: Some(5),
        ..new
    };
    assert_eq!(fresh(Some(&ran), &made, false), none);
    assert_eq!(fresh(Some(&own()), &made, false), none);
}
