//! Which data a container holds, against the scripted engine: the word on its volumes, and that a new volume gets one.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::engine::data_of;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.0"}}"#;

fn id(first: &str) -> String {
    format!("{first:0<64}")
}

fn container(id: &str) -> Value {
    json!({"on": "container.inspect", "frames": [{"ok": {"container": {
        "id": id, "name": "shared-db", "image": "db:1", "image_digest": format!("sha256:{}", self::id("bb")),
        "phase": "running", "created_ms": 1, "request": {}, "sleep": {"rule": "never"}}}}]})
}

/// A volume of the engine's: its name, its word and who mounts it.
fn volume(name: &str, data: Option<&str>, by: &str) -> Value {
    let labels = data.map(|d| json!({"dev.doze.volume": d}));
    json!({"name": name, "bytes": 1, "used_by": [by], "anonymous": false, "labels": labels.unwrap_or(json!({}))})
}

/// What `data_of` answers with these volumes, and what it asked for.
fn asked(
    tag: &str,
    id: &str,
    volumes: &[Value],
    known: Option<(String, String)>,
) -> ((String, String), Vec<String>) {
    let dir = std::env::temp_dir().join(format!("dzdt-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let list = json!({"on": "volume.list", "frames": [{"ok": {"volumes": volumes}}]});
    let script = [
        HELLO.to_owned(),
        container(id).to_string(),
        list.to_string(),
    ]
    .join("\n");
    let fake = FakeEngine::start(&dir, &script).unwrap();
    let got = data_of(fake.socket(), "shared-db", known).unwrap();
    let ops = fake.ops();
    drop(fake);
    let _ = std::fs::remove_dir_all(&dir);
    (got, ops)
}

#[test]
fn it_is_the_words_of_the_volumes_it_mounts_and_of_no_other() {
    let (me, other) = (id("5ea7"), id("0713"));
    let all = [
        volume("shared-db-wal", Some("w2"), &me),
        volume("shared-db-data", Some("w1"), &me),
        volume("shop-db-data", Some("no"), &other),
    ];
    let ((i, data), _) = asked("own", &me, &all, None);
    assert_eq!((i, data.as_str()), (me, "w1+w2"));
}

#[test]
fn a_volume_without_a_word_counts_by_its_name_and_none_at_all_by_the_container() {
    let me = id("5ea7");
    let ((_, data), _) = asked("name", &me, &[volume("f00d", None, &me)], None);
    assert_eq!(data, "f00d");
    let ((_, data), _) = asked("none", &me, &[], None);
    assert_eq!(data, me);
}

#[test]
fn what_is_known_stands_for_the_same_container_alone() {
    let (me, before) = (id("5ea7"), id("01d0"));
    let new = [volume("shared-db-data", Some("new"), &me)];
    let known = (me.clone(), "old".to_owned());
    let ((_, data), ops) = asked("same", &me, &new, Some(known));
    assert_eq!(
        (data.as_str(), ops),
        ("old", vec!["container.inspect".to_owned()])
    );
    let ((_, data), _) = asked("other", &me, &new, Some((before, "old".into())));
    assert_eq!(data, "new");
}
