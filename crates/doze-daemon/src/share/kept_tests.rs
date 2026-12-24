#![allow(clippy::unwrap_used)]
use super::super::fake::{SECRET, settings};
use super::*;
use serde_json::json;

fn kept(said: &Value) -> Kept {
    serde_json::from_value(said.clone()).unwrap()
}

#[test]
fn what_can_be_read_is_read_and_written_as_it_was() {
    let said = settings("db:1", 5000);
    let kept = kept(&said);
    let again: Kept = serde_json::from_value(serde_json::to_value(&kept).unwrap()).unwrap();
    assert_eq!(again, kept);
    assert_eq!(kept.read().unwrap().port(), 5000);
    assert_eq!(kept.image(), "db:1");
}

/// It stays in the file word for word, and nothing says a value of it.
#[test]
fn what_cannot_be_read_is_kept_as_it_is_and_not_said() {
    let mut newer = settings("db:1", 5000);
    newer["container"]["env"] = json!([SECRET]);
    let mut image = settings("db:1", 5000);
    image["container"]["image"] = json!("d b");
    let nothing = json!(7);
    for (said, shown) in [(&newer, "db:1"), (&image, "d b"), (&nothing, "")] {
        let kept = kept(said);
        assert_eq!(&serde_json::to_value(&kept).unwrap(), said);
        let why = kept.read().unwrap_err();
        assert!(why.contains("cannot be read"), "{why}");
        assert!(
            !format!("{why} {kept:?}").contains(SECRET),
            "{why} {kept:?}"
        );
        assert_eq!(kept.image(), shown);
    }
}

/// Deleting it needs its volumes' names, when they can be told.
#[test]
fn what_remains_has_the_volumes_that_can_be_told() {
    let mut newer = settings("db:1", 5000);
    newer["container"]["env"] = json!([SECRET]);
    let mut broken = newer.clone();
    broken["container"]["volumes"] = json!("data");
    for (said, volumes) in [(newer, 1), (broken, 0), (json!(7), 0)] {
        let i = kept(&said).remains().instance("db").unwrap();
        assert_eq!(i.container().unwrap().volumes.len(), volumes, "{said}");
    }
}
