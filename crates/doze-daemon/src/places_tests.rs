#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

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

    /// The block has run: it left its state folder.
    fn ran(&self, block: &str) {
        let cfg = self.cfg(NONE);
        std::fs::create_dir_all(Path::new(&cfg.data_dir).join("clusters").join(block)).unwrap();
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

fn named(stack: &str, block: &str, image: &str) -> String {
    format!(
        "stack = \"{stack}\"\ncontainer \"{block}\" {{\n  image = \"{image}\"\n  port = 7700\n}}\n"
    )
}

/// The container, and the volumes, are called after the stack: under a new name they are not found.
#[test]
fn a_stack_with_a_new_name_is_said_once_for_each_name() {
    let w = World::new("stack");
    let (shop, market) = (
        named("shop", "db", "postgres:18"),
        named("market", "db", "postgres:18"),
    );
    accept(&w.run(), &w.cfg(&shop)).unwrap();
    assert!(w.said(&market).is_empty(), "it never ran: there is nothing");
    w.ran("db");
    assert_eq!(
        w.said(&market),
        [
            "the stack was called shop when it last ran and is called market now, so db starts with what market has: nothing the first time. What it holds now is kept, in the container shop-db. To go on with it, put `stack = \"shop\"` in doze.hcl"
        ]
    );
    // Yes. A stack named after its git branch goes to and fro, and is asked about each name once.
    accept(&w.run(), &w.cfg(&market)).unwrap();
    assert!(w.said(&market).is_empty() && w.said(&shop).is_empty());
    let third = named("third", "db", "postgres:18");
    assert!(w.said(&third)[0].contains("was called market when it last ran"));
    accept(&w.run(), &w.cfg(&shop)).unwrap();
    let said = w.said(&third);
    assert!(
        said.len() == 1 && said[0].contains("container shop-db"),
        "{said:?}"
    );
    assert!(w.said(&market).is_empty());
}

/// It last ran with a doze that wrote no names: the project's record has the one it had.
#[test]
fn a_stack_that_an_older_doze_ran_has_the_name_on_its_record() {
    let w = World::new("record");
    w.ran("db");
    std::fs::write(w.0.join("run/places.json"), "{\"db\": \"own\"}").unwrap();
    assert!(w.said(&named("market", "db", "postgres:18")).is_empty());
    let record = r#"{"schema": 1, "config": "/x/doze.hcl", "name": "shop"}"#;
    std::fs::write(w.0.join("project.json"), record).unwrap();
    assert_eq!(w.said(&named("market", "db", "postgres:18")).len(), 1);
    assert!(w.said(&named("shop", "db", "postgres:18")).is_empty());
}

#[test]
fn a_block_with_a_new_name_is_known_by_its_image() {
    let w = World::new("block");
    accept(&w.run(), &w.cfg(&named("shop", "db", "postgres:17"))).unwrap();
    w.ran("db");
    let new = named("shop", "pg", "postgres:18");
    assert_eq!(
        w.said(&new),
        [
            "pg is new and starts empty, and db, of the same image (postgres), is not in doze.hcl any more. If pg is db with another name: its data is kept, in the container shop-db, and to go on with it, call the block db again"
        ]
    );
    assert!(w.said(&named("shop", "cache", "valkey:9")).is_empty());
    // Both are there: the second is another.
    let both = format!("{new}{}", OWN.replace("7700", "7701"));
    assert!(w.said(&both).is_empty());
    accept(&w.run(), &w.cfg(&new)).unwrap();
    assert!(w.said(&new).is_empty());
}

/// What was last ready on the data decides, not what doze.hcl said: a version that never came up wrote nothing.
#[test]
fn another_major_version_on_data_is_asked_about_once() {
    let w = World::new("version");
    let of = |tag: &str| named("shop", "db", &format!("postgres:{tag}"));
    accept(&w.run(), &w.cfg(&of("17"))).unwrap();
    assert!(w.said(&of("18")).is_empty(), "it has no data");
    w.ran("db");
    let dir = Path::new(&w.cfg(NONE).data_dir).join("clusters/db");
    let last = r#"{"id": "a", "ran": true, "image": "postgres:17", "mounts": [{"Volume": {"name": "v", "target": "/d", "read_only": false, "nocopy": false, "subpath": null}}]}"#;
    std::fs::write(dir.join("last-container.json"), last).unwrap();
    let said = w.said(&of("18"));
    assert!(
        said.len() == 1
            && said[0].contains("last used by postgres:17")
            && said[0].contains("doze backup db"),
        "{said:?}"
    );
    assert!(w.said(&of("17.5")).is_empty() && w.said(&of("latest")).is_empty());
    accept(&w.run(), &w.cfg(&of("18"))).unwrap();
    assert!(w.said(&of("18")).is_empty(), "it was answered");
    // It did not come up, and the old one is back.
    assert!(w.said(&of("17")).is_empty());
}

#[test]
fn an_image_is_known_without_its_version() {
    for (image, name) in [
        ("postgres:18", "postgres"),
        ("localhost:5000/pg", "localhost:5000/pg"),
        ("ghcr.io/a/b:1@sha256:00", "ghcr.io/a/b"),
    ] {
        assert_eq!(unversioned(image), name);
    }
}
