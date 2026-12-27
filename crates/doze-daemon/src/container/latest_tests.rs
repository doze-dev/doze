#![allow(clippy::unwrap_used)]

use super::*;
use std::time::Duration;

struct World(tempfile::TempDir);

impl World {
    fn note(&self, state: &str, name: &str, text: &str, age: u64) {
        let dir = self.0.path().join(state).join("clusters/db");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(dir.join(name))
            .unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }

    fn is(&self, name: &str) -> String {
        let file = self.0.path().join("old/clusters/db").join(name);
        std::fs::read_to_string(file).unwrap_or_default()
    }

    fn keep(&self) {
        keep(&self.0.path().join("here"), &self.0.path().join("old")).unwrap();
    }
}

fn last(id: &str, container: &str) -> String {
    format!("{{\"id\":\"{id}\",\"container\":\"{container}\",\"ran\":true,\"mounts\":[]}}")
}

fn volume(name: &str, at: &str) -> String {
    format!(
        "{{\"Volume\":{{\"name\":\"{name}\",\"target\":\"{at}\",\"read_only\":false,\"nocopy\":false,\"subpath\":null}}}}"
    )
}

#[test]
fn the_notes_of_the_later_run_stay() {
    let w = World(tempfile::tempdir().unwrap());
    w.note("old", last::FILE, &last("first", "shop-db"), 90);
    w.note("here", last::FILE, &last("second", "shop-db"), 10);
    w.note("old", first_start::FILE, "{\"old\":1}", 5);
    w.note("here", first_start::FILE, "{\"here\":1}", 10);
    w.note("old", kept::FILE, &format!("[{}]", volume("a", "/a")), 90);
    w.note("here", kept::FILE, &format!("[{}]", volume("b", "/b")), 10);
    w.keep();
    assert!(w.is(last::FILE).contains("second"));
    assert_eq!(w.is(first_start::FILE), "{\"old\":1}", "this one is later");
    let kept = w.is(kept::FILE);
    assert!(kept.contains("\"a\"") && kept.contains("\"b\""), "{kept}");
    w.keep();
    assert_eq!(w.is(kept::FILE), kept, "each is there once");
}

/// The later run was of a stack with another name: its containers are others.
#[test]
fn the_notes_of_another_container_replace_nothing() {
    let w = World(tempfile::tempdir().unwrap());
    w.note("old", last::FILE, &last("first", "shop-db"), 90);
    w.note("here", last::FILE, &last("second", "market-db"), 10);
    w.note("here", kept::FILE, &format!("[{}]", volume("b", "/b")), 10);
    w.keep();
    assert!(w.is(last::FILE).contains("first") && w.is(kept::FILE).is_empty());
}

#[test]
fn a_block_that_only_the_later_run_had_is_noted_too() {
    let w = World(tempfile::tempdir().unwrap());
    w.keep();
    w.note("here", last::FILE, &last("second", "shop-db"), 10);
    w.keep();
    assert!(w.is(last::FILE).contains("second"));
}
