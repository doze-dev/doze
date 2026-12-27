#![allow(clippy::unwrap_used)]

use super::*;

struct World(std::path::PathBuf);

impl World {
    fn new(tag: &str) -> World {
        let dir = std::env::temp_dir().join(format!("dzd-places-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        World(dir)
    }

    fn run(&self) -> RunDir {
        RunDir::of(&self.0)
    }

    fn cfg(&self, src: &str) -> Config {
        let env = BTreeMap::from([(
            "DOZE_HOME".to_owned(),
            self.0.join("home").to_string_lossy().into_owned(),
        )]);
        let path = self.0.join("doze.hcl").to_string_lossy().into_owned();
        crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
            doze_config::parse(src, &path, o, false)
        })
        .unwrap()
    }

    fn said(&self, src: &str) -> Vec<String> {
        let moves = moves(&self.run(), &self.cfg(src)).unwrap();
        moves.iter().map(Move::said).collect()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const OWN: &str = "container \"db\" {\n  image = \"postgres:18\"\n  port = 7700\n}\n";
const OFF: &str = "container \"db\" {\n  image = \"postgres:18\"\n  enabled = false\n}\n";
const NONE: &str = "app \"api\" {\n  run = \"true\"\n}\n";

fn shared(name: &str) -> String {
    format!(
        "container \"db\" {{\n  image = \"postgres:18\"\n  port = 5432\n  shared = true\n  shared_name = \"{name}\"\n}}\n"
    )
}

#[test]
fn each_way_the_data_can_move_is_said_with_what_is_kept() {
    let w = World::new("each");
    let (first, other) = (shared("postgres-18"), shared("analytics"));
    crate::share::record(&w.0.join("home"), "postgres-18");
    assert!(
        w.said(&first).is_empty(),
        "it never ran: nothing is left behind"
    );
    accept(&w.run(), &w.cfg(OWN)).unwrap();
    assert!(w.said(OWN).is_empty());
    assert_eq!(
        w.said(&first),
        [
            "db moves to the shared container postgres-18, and finds there what that has: nothing the first time. What it holds now is kept, in the container of its own"
        ]
    );
    accept(&w.run(), &w.cfg(&first)).unwrap();
    let short =
        "container \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n  shared = true\n}\n";
    assert!(w.said(short).is_empty(), "the name its image gives");
    assert_eq!(
        w.said(&other),
        [
            "db moves to the shared container analytics, and finds there what that has: nothing the first time. What it holds now is kept, in the shared container postgres-18"
        ]
    );
    assert_eq!(
        w.said(OWN),
        [
            "db moves to a container of this project\u{27}s own, and finds there what that has: nothing the first time. What it holds now is kept, in the shared container postgres-18"
        ]
    );
}

/// A block taken out, or turned off, still has its data where it was: put back elsewhere, that is asked.
#[test]
fn a_block_that_is_gone_for_a_while_keeps_its_place() {
    let w = World::new("gone");
    accept(&w.run(), &w.cfg(OWN)).unwrap();
    for without in [NONE, OFF] {
        assert!(w.said(without).is_empty());
        accept(&w.run(), &w.cfg(without)).unwrap();
        assert_eq!(w.said(&shared("postgres-18")).len(), 1, "{without}");
    }
}

/// The stack last ran with a doze that wrote no places: its containers were its own.
#[test]
fn a_stack_of_an_older_doze_had_containers_of_its_own() {
    let w = World::new("older");
    ctl::write_record(&w.run(), &w.cfg(OWN)).unwrap();
    assert_eq!(w.said(&shared("postgres-18")).len(), 1);
    assert!(w.said(OWN).is_empty());
}

/// The project was refused the shared container, or it was deleted: nothing of the block is in it, and nothing is asked.
#[test]
fn nothing_is_left_behind_in_a_shared_container_that_never_was() {
    let w = World::new("never");
    accept(&w.run(), &w.cfg(&shared("postgres-18"))).unwrap();
    assert!(w.said(OWN).is_empty());
    assert!(w.said(&shared("analytics")).is_empty());
    crate::share::record(&w.0.join("home"), "postgres-18");
    assert_eq!(w.said(OWN).len(), 1);
}

/// A file that is there and does not read is not a stack that never ran: what would be left behind is not known.
#[test]
fn a_damaged_note_is_no_missing_one() {
    let w = World::new("damaged");
    let file = w.0.join("run/places.json");
    for damaged in ["", "{\"db\": \"ow", "[]", "{\"db\": 1}"] {
        std::fs::write(&file, damaged).unwrap();
        let why = moves(&w.run(), &w.cfg(&shared("postgres-18"))).unwrap_err();
        assert!(why.contains("places.json"), "{why}");
        assert!(accept(&w.run(), &w.cfg(OWN)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
    }
    std::fs::remove_file(&file).unwrap();
    assert_eq!(moves(&w.run(), &w.cfg(OWN)), Ok(Vec::new()));
}
