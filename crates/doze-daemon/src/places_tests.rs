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
        let moves = moves(&self.run(), &self.cfg(src));
        moves.iter().map(|m| m.said("market")).collect()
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

/// The one place here that writes a shared container as doze.hcl does.
fn shared(image: &str) -> String {
    format!("container \"db\" {{\n  image = \"{image}\"\n  shared = true\n}}\n")
}

#[test]
fn each_way_the_data_can_move_is_said_with_what_is_kept() {
    let w = World::new("each");
    let (eighteen, seventeen) = (shared("postgres:18"), shared("postgres:17"));
    assert!(
        w.said(&eighteen).is_empty(),
        "it never ran: nothing is left behind"
    );
    accept(&w.run(), &w.cfg(OWN)).unwrap();
    assert!(w.said(OWN).is_empty());
    assert_eq!(
        w.said(&eighteen),
        [
            "db moves to the shared postgres:18: it starts empty there, or with what it left there before. What it holds now is kept, in the container of its own"
        ]
    );
    accept(&w.run(), &w.cfg(&eighteen)).unwrap();
    let respelled = shared("docker.io/library/postgres:18");
    assert!(w.said(&respelled).is_empty(), "the same image");
    assert_eq!(
        w.said(&seventeen),
        [
            "db moves to the shared postgres:17: it starts empty there, or with what it left there before. What it holds now is kept, in market\u{27}s part of the shared postgres:18"
        ]
    );
    assert_eq!(
        w.said(OWN),
        [
            "db moves to a container of this project\u{27}s own: it starts empty there, or with what it left there before. What it holds now is kept, in market\u{27}s part of the shared postgres:18"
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
        assert_eq!(w.said(&shared("postgres:18")).len(), 1, "{without}");
    }
}

/// The stack last ran with a doze that wrote no places: its containers were its own.
#[test]
fn a_stack_of_an_older_doze_had_containers_of_its_own() {
    let w = World::new("older");
    ctl::write_record(&w.run(), &w.cfg(OWN)).unwrap();
    assert_eq!(w.said(&shared("postgres:18")).len(), 1);
    assert!(w.said(OWN).is_empty());
}
