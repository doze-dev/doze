//! A renamed project's containers keep their data under the name that its stack had, and by now another project has that name.
//! The data and the name go together, so neither is touched, and it is said whose the name is.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::StackKey;
use std::path::{Path, PathBuf};

struct World {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
}

impl World {
    fn new() -> World {
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        World { sb, host }
    }

    fn project(&self, name: &str, stack: Option<&str>) -> PathBuf {
        let dir = self.sb.root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let stack = stack.map_or_else(String::new, |s| format!("stack = \"{s}\"\n"));
        let hcl = format!(
            "{stack}home = \"{}\"\n\napp \"notes\" {{\n  run = \"sleep 600\"\n}}\ncontainer \"db\" {{\n  image = \"postgres:18\"\n  port  = 7801\n}}\n",
            self.sb.home().display()
        );
        std::fs::write(dir.join("doze.hcl"), hcl).unwrap();
        dir
    }

    fn key(&self, dir: &Path) -> StackKey {
        StackKey::for_config(&self.sb.home(), &dir.join("doze.hcl"))
    }

    fn run(&self, dir: &Path, args: &[&str]) -> fixture::Ran {
        fixture::run_in(&self.sb, &self.host, Terminals::default(), false, dir, args)
    }

    fn ok(&self, dir: &Path, args: &[&str]) {
        let ran = self.run(dir, args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
    }

    /// It ran in `dir`, and its container kept data.
    fn ran(&self, dir: &Path) -> StackKey {
        self.ok(dir, &["up", "notes"]);
        self.ok(dir, &["down"]);
        let key = self.key(dir);
        let clusters = key.dir().join("clusters");
        std::fs::write(clusters.join("notes/mine"), "kept").unwrap();
        std::fs::create_dir_all(clusters.join("db")).unwrap();
        std::fs::write(clusters.join("db/first-start.json"), "{}").unwrap();
        key
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let all = std::fs::read_dir(self.sb.home().join("projects"));
        for e in all.into_iter().flatten().flatten() {
            let key = StackKey::new(e.path());
            if let Some(p) = doze_projects::daemon_pid(&key).filter(|p| p.alive) {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}

/// How the other project has the name `visits`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Other {
    /// A folder of its own says it, and has started its container.
    Ran,
    /// The same, and it runs at this moment, with the port that both fix, and never started its container.
    Runs,
    /// It is in the old place, called after the folder, and never ran.
    InTheOldPlace,
}

#[test]
fn data_whose_name_is_another_projects_by_now_stays_where_it_is() {
    if !setup::sockets() {
        return;
    }
    for how in [Other::Ran, Other::Runs, Other::InTheOldPlace] {
        let w = World::new();
        let old = w.ran(&w.project("visits", None));
        let guests = w.sb.root.join("guests");
        std::fs::rename(w.sb.root.join("visits"), &guests).unwrap();
        let other = match how {
            Other::Ran => {
                let other = w.project("other", Some("visits"));
                w.ran(&other);
                other
            }
            Other::Runs => {
                let other = w.project("other", Some("visits"));
                w.ok(&other, &["up", "notes"]);
                other
            }
            Other::InTheOldPlace => w.project("visits", None),
        };
        if how != Other::Ran {
            let held = w.sb.home().join("held");
            std::fs::create_dir_all(&held).unwrap();
            let project = std::fs::canonicalize(&w.sb.root).unwrap().join("visits");
            let note = serde_json::json!({ "project": project }).to_string();
            std::fs::write(held.join("visits-db.json"), note).unwrap();
        }
        let file = || std::fs::read_to_string(guests.join("doze.hcl")).unwrap();
        let before = file();
        for args in [
            &["up", "notes", "--take-data"][..],
            &["up", "--take-data", "--dry-run"],
        ] {
            let ran = w.run(&guests, args);
            let said = ran.stderr.replace('\n', " ");
            assert_ne!(ran.code, 0, "{how:?} {args:?}: {said}");
            for word in [
                "another project's by now",
                other.file_name().unwrap().to_str().unwrap(),
                "nothing was moved",
                "another `stack` in its doze.hcl",
            ] {
                assert!(said.contains(word), "{how:?} {args:?}, {word}: {said}");
            }
            assert_eq!(file(), before, "{how:?}");
            assert!(old.dir().exists() && !w.key(&guests).dir().join("clusters").exists());
        }
        // What it says to do is a way out.
        w.project(other.file_name().unwrap().to_str().unwrap(), Some("mine"));
        if how != Other::InTheOldPlace {
            // Its container starts anew under its own name, which it is asked about.
            w.ok(&other, &["-y", "up", "notes"]);
            w.ok(&other, &["down"]);
        }
        w.ok(&guests, &["up", "notes", "--take-data"]);
        assert!(file().contains("stack = \"visits\""), "{how:?}");
        w.ok(&guests, &["down"]);
        assert!(w.key(&guests).dir().join("clusters/notes/mine").exists());
    }
}
