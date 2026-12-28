//! A container created while somebody deletes its volumes, or puts them back, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::engine::{Prepared, ensure};
use super::super::reset_tests::HERE;
use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const VOLUME: &str = "shop-db-data";

fn id(first: &str) -> String {
    format!("{first:0<64}")
}

/// What the engine has as [`VOLUME`]: labelled as doze's, or not, mounted by `by`.
fn volume(ours: bool, by: &[String]) -> Value {
    let labels = match ours {
        true => json!({STACK_LABEL: "shop", BLOCK_LABEL: "db", VOLUME_LABEL: "v1"}),
        false => json!({}),
    };
    json!({"name": VOLUME, "bytes": 0, "used_by": by, "anonymous": false, "labels": labels})
}

fn list(volumes: &[Value]) -> Value {
    json!({"on": "volume.list", "frames": [{"ok": {"volumes": volumes}}]})
}

fn created(id: &str) -> Value {
    json!({"on": "container.create", "frames": [{"ok": {"container": {
        "id": id, "name": "shop-db", "image": "db:1", "image_digest": format!("sha256:{}", self::id("bb")),
        "phase": "created", "created_ms": 1, "request": {}, "sleep": {"rule": "never"}}}}]})
}

fn done(op: &str) -> Value {
    json!({"on": op, "repeat": true, "frames": [{"ok": {"done": {}}}]})
}

fn want(dir: &Path) -> (Want, FirstStart) {
    let src = "stack = \"shop\"\ncontainer \"db\" {\n  image = \"db:1\"\n  volume \"data\" { path = \"/data\" }\n}\n";
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let home = dir.join("h").to_string_lossy().into_owned();
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, true)
    })
    .unwrap();
    let i = cfg.instance("db").unwrap();
    let want = Want::new(&cfg, i, i.container().unwrap());
    (want, FirstStart::of(&cfg, "db"))
}

/// A project whose engine follows `script`, and what its daemon noted.
struct Asked {
    dir: PathBuf,
    fake: FakeEngine,
    noted: Mutex<Volumes>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn asked(tag: &str, script: &[Value]) -> Asked {
    let dir = std::env::temp_dir().join(format!("dzcr-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let not_there = json!({"on": "container.inspect", "repeat": true, "frames": [{"err": {"code": "not-found", "message": "no"}}]});
    let image = json!({"on": "image.list", "repeat": true, "frames": [{"ok": {"images": [{"digest": format!("sha256:{}", id("bb")),
        "references": ["docker.io/library/db:1"], "platform": {"os": "linux", "architecture": HERE},
        "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}]}}]});
    let hello = json!({"hello": {"proto": 1, "version": "0.1.0"}});
    let lines: Vec<String> = [&hello, &not_there, &image]
        .into_iter()
        .chain(script)
        .map(Value::to_string)
        .collect();
    let fake = FakeEngine::start(&dir.join("r"), &lines.join("\n")).unwrap();
    Asked {
        dir,
        fake,
        noted: Mutex::default(),
    }
}

impl Asked {
    fn ensure(&self) -> Result<Prepared, String> {
        let (want, first) = want(&self.dir);
        ensure(
            self.fake.socket(),
            &want,
            &first,
            &self.noted,
            &Default::default(),
        )
    }

    /// How often it was asked for `op`.
    fn times(&self, op: &str) -> usize {
        self.fake.ops().iter().filter(|o| *o == op).count()
    }
}

#[test]
fn one_on_the_volumes_that_were_there_is_kept() {
    let me = id("a1");
    // Its own, and one that a person made without a word before doze came.
    for (tag, ours) in [("own", true), ("theirs", false)] {
        let mine = std::slice::from_ref(&me);
        let a = asked(
            tag,
            &[
                list(&[volume(ours, &[])]),
                list(&[volume(ours, &[])]),
                created(&me),
                list(&[volume(ours, mine)]),
            ],
        );
        assert_eq!(a.ensure().unwrap().id, me);
        assert_eq!(a.times("container.remove"), 0);
    }
}

/// Somebody deletes the volume and puts it back by hand, with their data, in the moment between doze's look and the
/// container. It is never deleted, and nothing starts on it unasked, however often a client calls.
#[test]
fn a_volume_that_somebody_put_back_by_hand_is_never_deleted() {
    let me = id("a1");
    let theirs = || list(&[volume(false, &[])]);
    let a = asked(
        "back",
        &[
            list(&[volume(true, &[])]),
            list(&[volume(true, &[])]),
            created(&me),
            list(&[volume(false, std::slice::from_ref(&me))]),
            done("container.remove"),
            theirs(),
            theirs(),
        ],
    );
    for _ in 0..3 {
        let why = a.ensure().unwrap_err();
        assert!(
            why.contains(VOLUME) && why.contains("does not delete it"),
            "{why}"
        );
    }
    assert_eq!((a.times("volume.remove"), a.times("volume.create")), (0, 0));
    assert_eq!(
        (a.times("container.create"), a.times("container.start")),
        (1, 0)
    );
    // Not by force: one that somebody started meanwhile is not removed either.
    let seen = a.fake.seen();
    let removed = seen
        .iter()
        .find(|l| l.contains("container.remove"))
        .unwrap();
    assert!(
        removed.contains(&me) && removed.contains(r#""force":false"#),
        "{removed}"
    );
}

/// `docker volume rm`, a prune, or another engine: the record says that there was data. A wake comes by itself, so the
/// refusal holds until a person says that it may begin empty.
#[test]
fn a_volume_that_held_data_and_is_gone_is_not_made_again_unasked() {
    let me = id("a1");
    let a = asked(
        "held",
        &[
            list(&[]),
            list(&[]),
            list(&[volume(false, &[])]),
            list(&[volume(false, &[])]),
            created(&me),
            list(&[volume(false, std::slice::from_ref(&me))]),
        ],
    );
    std::fs::create_dir_all(&a.dir).unwrap();
    let (_, first) = want(&a.dir);
    std::fs::create_dir_all(first.folder()).unwrap();
    let record = json!({VOLUME: {"id": "v1", "settled": true}}).to_string();
    std::fs::write(first.folder().join("first-start.json"), record).unwrap();
    for _ in 0..2 {
        let why = a.ensure().unwrap_err();
        assert!(
            why.contains(VOLUME) && why.contains("doze reset db"),
            "{why}"
        );
    }
    assert_eq!(
        (a.times("volume.create"), a.times("container.create")),
        (0, 0)
    );
    // An empty one of that name, made by hand.
    assert_eq!(a.ensure().unwrap().id, me);
}

/// Which volumes held data is not known then: one that is not there may have.
#[test]
fn a_record_that_does_not_read_lets_no_missing_volume_be_made() {
    for damaged in ["{\"shop-db-da", r#"{"shop-db-data": {"id": 7}}"#, ""] {
        let a = asked("damaged", &[list(&[]), list(&[])]);
        let (_, first) = want(&a.dir);
        std::fs::create_dir_all(first.folder()).unwrap();
        let file = first.folder().join("first-start.json");
        std::fs::write(&file, damaged).unwrap();
        let why = a.ensure().unwrap_err();
        for said in [&*file.to_string_lossy(), VOLUME, "delete that file"] {
            assert!(why.contains(said), "{why}");
        }
        assert_eq!(a.times("volume.create"), 0);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
    }
}

/// Nothing is at stake with its volumes there: the record is kept for a person, and begun again.
#[test]
fn a_record_that_does_not_read_keeps_no_volume_from_its_container() {
    let me = id("a1");
    let a = asked(
        "aside",
        &[
            list(&[volume(true, &[])]),
            list(&[volume(true, &[])]),
            created(&me),
            list(&[volume(true, std::slice::from_ref(&me))]),
        ],
    );
    let (_, first) = want(&a.dir);
    std::fs::create_dir_all(first.folder()).unwrap();
    let file = first.folder().join("first-start.json");
    std::fs::write(&file, "{").unwrap();
    assert_eq!(a.ensure().unwrap().id, me);
    let aside = file.with_file_name("first-start.json.bad");
    assert_eq!(std::fs::read_to_string(aside).unwrap(), "{");
}

/// Deleted by whoever is asked to, it is made again with its word on whose it is.
#[test]
fn once_that_volume_is_gone_the_container_is_made_on_a_new_one() {
    let (first, second) = (id("a1"), id("a2"));
    let a = asked(
        "gone",
        &[
            list(&[volume(true, &[])]),
            list(&[volume(true, &[])]),
            created(&first),
            list(&[volume(false, std::slice::from_ref(&first))]),
            done("container.remove"),
            list(&[]),
            list(&[]),
            json!({"on": "volume.create", "frames": [{"ok": {"volume": volume(true, &[])}}]}),
            list(&[volume(true, &[])]),
            created(&second),
            list(&[volume(true, std::slice::from_ref(&second))]),
        ],
    );
    a.ensure().unwrap_err();
    assert_eq!(a.ensure().unwrap().id, second);
    assert_eq!(a.times("volume.remove"), 0);
}

/// Not looked at, it would be taken for a good one at the next start.
#[test]
fn one_whose_volumes_cannot_be_looked_at_is_taken_back() {
    let a = asked(
        "unseen",
        &[
            list(&[volume(true, &[])]),
            list(&[volume(true, &[])]),
            created(&id("a1")),
            done("container.remove"),
        ],
    );
    a.ensure().unwrap_err();
    assert_eq!(a.fake.ops().last().unwrap(), "container.remove");
}

/// The volume went, and another block's daemon made its own of that name in the moment before the container was created.
#[test]
fn a_volume_that_became_another_blocks_is_left_to_it() {
    let me = id("a1");
    let theirs = json!({"name": VOLUME, "bytes": 0, "used_by": [], "anonymous": false,
        "labels": {STACK_LABEL: "shop-db", BLOCK_LABEL: "x"}});
    let a = asked(
        "another",
        &[
            list(&[volume(true, &[])]),
            list(&[volume(true, &[])]),
            created(&me),
            list(&[theirs]),
            done("container.remove"),
        ],
    );
    let why = a.ensure().unwrap_err();
    assert!(why.contains("the block x of the stack shop-db"), "{why}");
    assert_eq!(
        (a.times("container.remove"), a.times("volume.remove")),
        (1, 0)
    );
    assert_eq!(a.times("container.start"), 0);
}
