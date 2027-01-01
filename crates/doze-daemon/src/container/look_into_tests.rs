//! Whether a first start was finished, against the scripted engine: what is noted, what is looked into, what is refused and
//! what is not. Nothing here may ever ask the engine to delete.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::super::reset_tests::*;
use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

const NAME: &str = "shop-db-data";
const ID: &str = "v1";
/// The run of its container that its first start was: as [`its`] shows it, but for `created`.
const RUN: &str = "c1/5";

fn own(_: &Engine, _: &[String]) -> Result<Vec<String>, String> {
    Ok(vec!["/var/lib/postgresql/data".into()])
}

fn elsewhere(_: &Engine, _: &[String]) -> Result<Vec<String>, String> {
    Ok(vec!["/var/www/html".into()])
}

fn unknown(_: &Engine, _: &[String]) -> Result<Vec<String>, String> {
    Err("no such image".into())
}

fn full(_: &Engine, _: &str, all: &[At]) -> Result<Vec<bool>, String> {
    Ok(vec![true; all.len()])
}

fn empty(_: &Engine, _: &str, all: &[At]) -> Result<Vec<bool>, String> {
    Ok(vec![false; all.len()])
}

fn unseen(_: &Engine, _: &str, _: &[At]) -> Result<Vec<bool>, String> {
    Err("it cannot be mounted".into())
}

fn never(_: &Engine, _: &str, _: &[At]) -> Result<Vec<bool>, String> {
    panic!("nothing is looked into here")
}

fn scripts(_: &Engine, _: &str, _: &str) -> bool {
    true
}

fn no_scripts(_: &Engine, _: &str, _: &str) -> bool {
    false
}

const LOOKS: Eyes = Eyes {
    declares: own,
    serves: |_, _| Serves::default(),
    has: scripts,
    written: full,
};

fn seeing(p: &ContainerPlanner, eyes: Eyes) -> Arc<ContainerPlanner> {
    Arc::new(ContainerPlanner { eyes, ..p.clone() })
}

/// db, its volume made by doze with the word [`ID`], and a start on it noted.
fn began(s: &Scratch, eyes: Eyes) -> Arc<ContainerPlanner> {
    let p = seeing(&planner(&s.0, DB), eyes);
    let made = BTreeMap::from([(NAME.to_owned(), ID.to_owned())]);
    p.first.begin(&p.want, &made).unwrap();
    let _fake = engine_with(s, &its("created", &json!({})), &[labelled(ID)]);
    p.first_begins().unwrap();
    p.first.runs_as(&[NAME.to_owned()], RUN).unwrap();
    p.began.is_noted();
    p
}

fn labelled(id: &str) -> Value {
    let labels = json!({"dev.doze.stack": "shop", "dev.doze.block": "db", VOLUME_LABEL: id});
    volume(NAME, labels, &[OURS])
}

/// db's container in `phase`, with the other `fields`.
fn its(phase: &str, fields: &Value) -> Value {
    let mut v = made(OURS, "shop-db", &ours());
    let c = v["ok"]["container"].as_object_mut().unwrap();
    c.insert("id".into(), "c1".into());
    c.insert("phase".into(), phase.into());
    if phase != "created" {
        c.insert("started_ms".into(), 5.into());
    }
    for (k, v) in fields.as_object().unwrap() {
        c.insert(k.clone(), v.clone());
    }
    v
}

fn engine_with(s: &Scratch, container: &Value, all: &[Value]) -> FakeEngine {
    start(
        &s.0,
        &[
            always("container.inspect", container),
            always("volume.list", &volumes(all)),
        ],
    )
}

fn came(p: &ContainerPlanner) -> Came {
    p.first.marks(&[NAME.to_owned()])[0].came.clone()
}

fn deletes_nothing(fake: &FakeEngine) {
    let ops = fake.ops();
    let bad = |op: &&String| op.contains("remove") || op.contains("prune");
    assert!(!ops.iter().any(|op| bad(&op)), "{ops:?}");
}

fn exited(code: i32) -> Value {
    its("exited", &json!({"exit_code": code}))
}

#[test]
fn a_cut_first_start_is_refused_and_stays_so() {
    let s = Scratch::new("cut");
    let p = began(&s, LOOKS);
    let fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    let it = p.unfinished().unwrap();
    assert_eq!(it.volumes, [NAME]);
    assert!(
        it.happened()
            .ends_with("it was stopped before it was ready")
    );
    assert!(!it.cut.failed, "a stop is no mistake of its program");
    // It is looked into once.
    let again = seeing(
        &p,
        Eyes {
            written: never,
            ..LOOKS
        },
    );
    assert_eq!(again.unfinished(), Some(it));
    // And known without an engine.
    drop(fake);
    assert!(p.noted_unfinished().is_some());
}

#[test]
fn a_mistake_in_a_script_is_told_with_where_it_is_said() {
    let s = Scratch::new("mistake");
    let p = began(&s, LOOKS);
    let fake = engine_with(&s, &exited(3), &[labelled(ID)]);
    let it = p.unfinished().unwrap();
    assert!(it.happened().contains("exit code 3"), "{it:?}");
    assert!(it.ways().starts_with("`doze logs db` says why"), "{it:?}");
    deletes_nothing(&fake);
}

#[test]
fn a_kill_and_too_little_memory_are_told_apart() {
    for (tag, fields, words) in [
        ("killed", json!({"exit_code": 137}), "it was killed before"),
        ("oom", json!({"exit_code": 137, "oom": true}), "more memory"),
        (
            "stop",
            json!({"exit_code": 0, "stopped_by": "a person"}),
            "it was stopped",
        ),
    ] {
        let s = Scratch::new(tag);
        let p = began(&s, LOOKS);
        let _fake = engine_with(&s, &its("exited", &fields), &[labelled(ID)]);
        let said = p.unfinished().unwrap().happened();
        assert!(said.contains(words), "{tag}: {said}");
    }
}

/// What is found in the volume, and what its image does with it: none of these is refused, and the next start is one more
/// first start.
#[test]
fn an_empty_volume_and_one_that_is_not_set_up_once_start_as_ever() {
    for (tag, eyes, noted) in [
        (
            "empty",
            Eyes {
                written: empty,
                ..LOOKS
            },
            Came::New,
        ),
        (
            "elsewhere",
            Eyes {
                declares: elsewhere,
                written: never,
                ..LOOKS
            },
            Came::Begun,
        ),
        (
            "no scripts",
            Eyes {
                has: no_scripts,
                ..LOOKS
            },
            Came::New,
        ),
        (
            "not known",
            Eyes {
                declares: unknown,
                ..LOOKS
            },
            Came::New,
        ),
    ] {
        let s = Scratch::new("ordinary");
        let p = began(&s, eyes);
        let fake = engine_with(&s, &exited(1), &[labelled(ID)]);
        assert_eq!(p.unfinished(), None, "{tag}");
        assert_eq!(came(&p), noted, "{tag}");
        // Looked into once for one start, so warned of once.
        assert_eq!(
            seeing(
                &p,
                Eyes {
                    written: never,
                    ..eyes
                }
            )
            .unfinished(),
            None,
            "{tag}"
        );
        deletes_nothing(&fake);
    }
}

/// A folder for scripts that a person mounts is there once the container started, in any image: only the image counts, and
/// the answer of the first start stays.
#[test]
fn the_image_is_asked_only_before_its_container_first_starts() {
    let s = Scratch::new("asked");
    let p = began(
        &s,
        Eyes {
            has: no_scripts,
            ..LOOKS
        },
    );
    let _fake = engine_with(&s, &exited(2), &[labelled(ID)]);
    assert_eq!(p.unfinished(), None);
    let again = seeing(&p, LOOKS);
    again.first_begins().unwrap();
    assert_eq!(again.unfinished(), None);
}

/// Its container started before doze asked: nothing is known, so nothing is refused.
#[test]
fn an_image_that_was_never_asked_is_no_reason_to_refuse() {
    let s = Scratch::new("never-asked");
    let p = seeing(&planner(&s.0, DB), LOOKS);
    let made = BTreeMap::from([(NAME.to_owned(), ID.to_owned())]);
    p.first.begin(&p.want, &made).unwrap();
    let _fake = engine_with(
        &s,
        &its("exited", &json!({"exit_code": 1, "started_ms": 5})),
        &[labelled(ID)],
    );
    p.first_begins().unwrap();
    assert_eq!(p.unfinished(), None);
}

#[test]
fn what_cannot_be_seen_may_have_been_written() {
    let s = Scratch::new("unseen");
    let p = began(
        &s,
        Eyes {
            written: unseen,
            ..LOOKS
        },
    );
    let _fake = engine_with(&s, &exited(1), &[labelled(ID)]);
    assert!(p.unfinished().is_some());
}

/// Ctrl-C and a second `up`: the program goes on with its setup.
#[test]
fn one_that_runs_still_is_waited_for() {
    for phase in ["waking", "running", "dozing"] {
        let s = Scratch::new(phase);
        let p = began(
            &s,
            Eyes {
                written: never,
                ..LOOKS
            },
        );
        let _fake = engine_with(&s, &its(phase, &json!({})), &[labelled(ID)]);
        assert_eq!(p.unfinished(), None, "{phase}");
        assert_eq!(came(&p), Came::Begun, "{phase}");
        assert!(p.sets_up(), "{phase}: a backup would cut it");
    }
}

#[test]
fn a_copy_is_refused_only_while_it_sets_up_its_images_data() {
    let s = Scratch::new("copyplain");
    let p = began(
        &s,
        Eyes {
            has: no_scripts,
            ..LOOKS
        },
    );
    let _fake = engine_with(&s, &its("running", &json!({})), &[labelled(ID)]);
    assert!(!p.sets_up());
}

#[test]
fn a_cut_one_is_copied_for_who_names_it() {
    let s = Scratch::new("named");
    let p = began(&s, LOOKS);
    let _fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    let (does, said) = p.copies().unwrap();
    assert_eq!(does, Copies::Named);
    assert!(said.is_some());
    assert!(!p.sets_up());
}

#[test]
fn one_that_was_ready_once_is_never_asked_about() {
    let s = Scratch::new("ready");
    let p = began(
        &s,
        Eyes {
            written: never,
            ..LOOKS
        },
    );
    p.first.settle(&p.want, None, true).unwrap();
    // No engine answers here, and none is needed.
    assert_eq!(p.unfinished(), None);
    assert_eq!(p.copies().unwrap().0, Copies::AsAny);
    p.first_begins().unwrap();
    assert_eq!(p.unfinished(), None);
}

#[test]
fn one_of_an_older_doze_or_of_somebody_else_starts_as_ever() {
    let s = Scratch::new("older");
    let p = seeing(
        &planner(&s.0, DB),
        Eyes {
            written: never,
            ..LOOKS
        },
    );
    assert_eq!(p.unfinished(), None, "no record");
    let file = p.first.folder().join("first-start.json");
    std::fs::create_dir_all(p.first.folder()).unwrap();
    let old = json!({NAME: {"id": ID, "settled": false, "values": {}}});
    std::fs::write(&file, old.to_string()).unwrap();
    p.first_begins().unwrap();
    assert_eq!(came(&p), Came::Unknown);
    assert_eq!(p.unfinished(), None, "a record of an older doze");
    std::fs::write(&file, "{ half").unwrap();
    assert_eq!(p.unfinished(), None, "a record that does not read");
}

#[test]
fn used_as_it_is_is_kept_until_the_volume_is_another() {
    let s = Scratch::new("asis");
    let p = began(&s, LOOKS);
    let fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    assert!(p.unfinished().is_some());
    p.use_as_it_is(false).unwrap();
    assert_eq!(p.unfinished(), None);
    // Cut again before it is ready: a person has said it.
    p.first_begins().unwrap();
    assert_eq!(p.unfinished(), None);
    assert!(p.first.held(&p.want, [NAME.to_owned()].iter()).unwrap() == [NAME]);
    // A reset makes another volume.
    let made = BTreeMap::from([(NAME.to_owned(), "v2".to_owned())]);
    p.first.begin(&p.want, &made).unwrap();
    assert_eq!(came(&p), Came::New);
    deletes_nothing(&fake);
}

#[test]
fn as_it_is_before_anybody_looked() {
    let s = Scratch::new("asisfirst");
    let p = began(
        &s,
        Eyes {
            written: never,
            ..LOOKS
        },
    );
    let _fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    p.use_as_it_is(false).unwrap();
    assert_eq!(p.unfinished(), None);
    assert_eq!(came(&p), Came::AsItIs);
}

#[test]
fn as_it_is_changes_nothing_of_one_that_starts_or_is_finished() {
    let s = Scratch::new("asisrun");
    let p = began(&s, LOOKS);
    let _fake = engine_with(&s, &its("running", &json!({})), &[labelled(ID)]);
    assert!(p.use_as_it_is(true).is_err());
    assert_eq!(came(&p), Came::Begun);
    p.first.settle(&p.want, None, true).unwrap();
    assert!(!p.use_as_it_is(true).unwrap());
}

/// Which run its first start was is not known: that nobody started it without doze is as likely.
#[test]
fn one_whose_run_is_not_known_is_not_said_to_be_started_without_doze() {
    let row = |run: &str, seen: u64| {
        let m = Mark {
            exposes: Vec::new(),
            another: false,
            volume: NAME.into(),
            id: ID.into(),
            settled: false,
            came: Came::Begun,
            keeps: Keeps::SetsUp,
            run: run.into(),
            missed: String::new(),
            opened: Vec::new(),
        };
        let v = its("asleep", &json!({"started_ms": seen}));
        let v: ContainerView = serde_json::from_value(v["ok"]["container"].clone()).unwrap();
        (missed(&m, Some(&v)).is_some(), run_of(&v))
    };
    assert!(!row("", 9).0);
    assert!(row("another/7", 9).0);
    let same = row("", 9).1;
    assert!(!row(&same, 9).0);
}

/// Deleted with the engine's own commands, or made again there: the note is of another volume.
#[test]
fn a_volume_that_is_gone_or_another_is_not_the_one_noted() {
    for (tag, all) in [("gone", vec![]), ("another", vec![labelled("v2")])] {
        let s = Scratch::new(tag);
        let p = began(&s, LOOKS);
        {
            let _fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
            assert!(p.unfinished().is_some());
        }
        let _fake = engine_with(&s, &its("asleep", &json!({})), &all);
        assert_eq!(p.unfinished(), None, "{tag}");
    }
}

/// A half made one that a program is ready on is half made still.
#[test]
fn being_ready_on_a_half_made_one_makes_it_no_more_whole() {
    let s = Scratch::new("halfready");
    let p = began(&s, LOOKS);
    let _fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    assert!(p.unfinished().is_some());
    p.first.settle(&p.want, None, true).unwrap();
    assert!(p.unfinished().is_some());
}

/// The wrong port: late, and whole. After "as it is" a start that gets ready settles it.
#[test]
fn a_late_one_is_settled_once_it_is_ready() {
    let s = Scratch::new("late");
    let p = began(&s, LOOKS);
    let _fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    assert!(p.unfinished().is_some());
    p.use_as_it_is(false).unwrap();
    p.first_begins().unwrap();
    p.first.settle(&p.want, None, true).unwrap();
    assert!(p.first.marks(&[NAME.to_owned()])[0].settled);
}

/// A restore puts back what the copy was: half made, and nothing starts on it by itself.
#[test]
fn a_restored_copy_of_a_half_made_one_is_half_made() {
    let s = Scratch::new("restored");
    let p = began(&s, LOOKS);
    let fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    assert!(p.unfinished().is_some());
    let copies = p.first.of_copies(&[("data", NAME)]);
    p.first.restored(&[("data", NAME, "v2")], &copies).unwrap();
    drop(fake);
    let fake = engine_with(&s, &its("asleep", &json!({})), &[labelled("v2")]);
    assert!(p.unfinished().is_some());
    deletes_nothing(&fake);
}

/// Whatever is in the record, a whole database starts, is copied, and can be used as it is; what did not read is kept.
#[test]
fn a_record_that_does_not_read_refuses_nothing() {
    let whole = json!({NAME: {"id": ID, "settled": true}}).to_string();
    for text in ["", "null", "[]", "{ not json", "{\"a\": 1}", &whole[..20]] {
        let s = Scratch::new("unread");
        let p = seeing(&planner(&s.0, DB), LOOKS);
        let file = p.first.folder().join("first-start.json");
        std::fs::create_dir_all(p.first.folder()).unwrap();
        std::fs::write(&file, text).unwrap();
        let _fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
        assert_eq!(p.unfinished(), None, "{text}");
        assert_eq!(p.copies().unwrap().0, Copies::AsAny, "{text}");
        p.use_as_it_is(false).unwrap();
        p.first_begins().unwrap();
        let aside = file.with_file_name("first-start.json.bad");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), text);
        // The next one is begun, and says that the volume holds data.
        let ran = super::super::first_start::Ran {
            volumes: BTreeMap::from([(NAME.to_owned(), ID.to_owned())]),
            ..Default::default()
        };
        p.first.settle(&p.want, Some(&ran), false).unwrap();
        assert!(p.first.marks(&[NAME.to_owned()])[0].settled, "{text}");
    }
}

/// A word that this version does not know says nothing, and what stands beside it counts.
#[test]
fn a_record_of_a_newer_doze_refuses_nothing() {
    let s = Scratch::new("newer");
    let p = seeing(&planner(&s.0, DB), LOOKS);
    let file = p.first.folder().join("first-start.json");
    std::fs::create_dir_all(p.first.folder()).unwrap();
    let newer = json!({
        NAME: {"id": ID, "settled": false, "first": {"odd": 1}, "keeps": "odd"},
        "other": {"id": "v9", "settled": true},
    });
    std::fs::write(&file, newer.to_string()).unwrap();
    let _fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    assert_eq!(p.unfinished(), None);
    p.first_begins().unwrap();
    assert!(file.exists(), "it reads");
    assert!(p.first.marks(&["other".to_owned()])[0].settled);
}

/// Killed at each write of the record: the file is the one before or the one after, and neither lets a half made volume
/// start, nor refuses one that nothing was started on.
#[test]
fn killed_at_every_write_of_the_record() {
    let s = Scratch::new("kills");
    let p = seeing(&planner(&s.0, DB), LOOKS);
    let fake = engine_with(&s, &its("asleep", &json!({})), &[labelled(ID)]);
    let file = p.first.folder().join("first-start.json");
    let beside = file.with_extension("json.tmp");
    let made = BTreeMap::from([(NAME.to_owned(), ID.to_owned())]);
    // (the step, whether what is then on the disk is refused; a program has written since `first_begins`)
    type Step = fn(&ContainerPlanner);
    let steps: [(Step, bool); 4] = [
        (|p| p.first_begins().unwrap(), true),
        (|p| drop(p.unfinished()), true),
        (|p| assert!(p.use_as_it_is(false).unwrap()), false),
        (|p| p.first.settle(&p.want, None, true).unwrap(), false),
    ];
    p.first.begin(&p.want, &made).unwrap();
    assert_eq!(p.unfinished(), None, "nothing was started on it");
    fake.answer(&on("container.inspect", &its("created", &json!({}))))
        .unwrap();
    for (at, (step, refused)) in steps.iter().enumerate() {
        step(&p);
        let whole = std::fs::read(&file).unwrap();
        for cut in [0, whole.len() / 2, whole.len()] {
            // What a kill leaves beside it is not read.
            std::fs::write(&beside, &whole[..cut]).unwrap();
            let next = seeing(&planner(&s.0, DB), LOOKS);
            assert_eq!(next.unfinished().is_some(), *refused, "step {at}, {cut}");
            std::fs::write(&file, &whole).unwrap();
        }
    }
}

/// An unnamed volume is as good as a named one.
#[test]
fn an_unnamed_volume_is_noted_before_its_container_starts() {
    let s = Scratch::new("unnamed");
    let p = planner(&s.0, DB);
    let name = [DRAWN.to_owned()];
    p.first.unnamed(&name).unwrap();
    p.first.unnamed(&name).unwrap();
    p.first.came(&name, Came::begins).unwrap();
    // Noted again, as at each `up` before it ran: what began stays.
    p.first.unnamed(&name).unwrap();
    assert_eq!(p.first.marks(&name)[0].came, Came::Begun);
}

#[test]
fn a_path_is_its_images_own_at_under_and_above_it() {
    let all = ["/var/lib/postgresql/data".to_owned()];
    for (path, own) in [
        ("/var/lib/postgresql/data", true),
        ("/var/lib/postgresql", true),
        ("/var/lib/postgresql/data/pg_wal", true),
        ("/var/lib/postgresql/database", false),
        ("/data", false),
    ] {
        assert_eq!(lies_at(path, &all), own, "{path}");
    }
    assert!(!lies_at("/data", &[]));
}
