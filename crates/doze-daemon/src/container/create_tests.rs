//! A container created while somebody deletes its volumes, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::path::Path;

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
    json!({"on": op, "frames": [{"ok": {"done": {}}}]})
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

/// What became of the container, and every op it took.
fn made(tag: &str, script: &[Value]) -> (Result<String, String>, Vec<String>) {
    let dir = std::env::temp_dir().join(format!("dzcr-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let hello = json!({"hello": {"proto": 1, "version": "0.1.0"}});
    let lines: Vec<String> = [&hello]
        .into_iter()
        .chain(script)
        .map(Value::to_string)
        .collect();
    let fake = FakeEngine::start(&dir.join("r"), &lines.join("\n")).unwrap();
    let mut c = Client::connect(fake.socket()).unwrap();
    let (want, first) = want(&dir);
    let v = create(&mut c, &want, None, &first, &Mutex::default());
    let ops = fake.ops();
    drop((c, fake));
    let _ = std::fs::remove_dir_all(&dir);
    (v.map(|v| v.id), ops)
}

#[test]
fn one_on_the_volumes_that_were_there_is_kept() {
    let me = id("a1");
    // Its own, and one that a person made without a word before doze came.
    for (tag, ours) in [("own", true), ("theirs", false)] {
        let script = [
            list(&[volume(ours, &[])]),
            created(&me),
            list(&[volume(ours, std::slice::from_ref(&me))]),
        ];
        let (v, ops) = made(tag, &script);
        assert_eq!(v.unwrap(), me);
        assert_eq!(ops, ["volume.list", "container.create", "volume.list"]);
    }
}

#[test]
fn one_whose_volume_was_deleted_meanwhile_is_made_again_on_one_of_its_own() {
    let (first, second) = (id("a1"), id("a2"));
    let script = [
        list(&[volume(true, &[])]),
        created(&first),
        list(&[volume(false, std::slice::from_ref(&first))]),
        done("container.remove"),
        done("volume.remove"),
        list(&[]),
        json!({"on": "volume.create", "frames": [{"ok": {"volume": volume(true, &[])}}]}),
        created(&second),
        list(&[volume(true, std::slice::from_ref(&second))]),
    ];
    let (v, ops) = made("again", &script);
    assert_eq!(v.unwrap(), second);
    let want = [
        "volume.list",
        "container.create",
        "volume.list",
        "container.remove",
        "volume.remove",
        "volume.list",
        "volume.create",
        "container.create",
        "volume.list",
    ];
    assert_eq!(ops, want);
}

#[test]
fn a_volume_that_another_container_mounts_too_is_not_deleted() {
    let me = id("a1");
    let script = [
        list(&[volume(true, &[])]),
        created(&me),
        list(&[volume(false, &[me.clone(), id("b2")])]),
        done("container.remove"),
    ];
    let (v, ops) = made("shared", &script);
    assert!(v.unwrap_err().contains(VOLUME));
    assert!(!ops.contains(&"volume.remove".to_owned()), "{ops:?}");
}

/// Not looked at, it would be taken for a good one at the next start.
#[test]
fn one_whose_volumes_cannot_be_looked_at_is_taken_back() {
    let script = [
        list(&[volume(true, &[])]),
        created(&id("a1")),
        done("container.remove"),
    ];
    let (v, ops) = made("unseen", &script);
    v.unwrap_err();
    assert_eq!(ops.last().unwrap(), "container.remove");
}
