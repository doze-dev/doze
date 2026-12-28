//! Each thing a doze home may have in it, against what is still needed: what goes, and what is somebody's data.
#![allow(clippy::unwrap_used)]

use super::*;

/// A folder of its own, removed when dropped.
struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let at = std::env::temp_dir().join(format!("dz-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        Home(at)
    }
    fn file(&self, parts: &[&str]) {
        let at = parts.iter().fold(self.0.clone(), |p, x| p.join(x));
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "0123456789").unwrap();
    }
    fn empty(&self, at: &str) {
        let at = self.0.join(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "").unwrap();
    }
    /// A project of doze's, by its record.
    fn project(&self, name: &str) {
        self.file(&["projects", name, "clusters", "db", "data"]);
        let record = self.0.join("projects").join(name).join("project.json");
        std::fs::write(record, r#"{"schema": 1, "config": "/w/shop/doze.hcl"}"#).unwrap();
    }
    fn names(&self, all: &[PathBuf]) -> Vec<String> {
        let name = |p: &PathBuf| {
            let rest = p.strip_prefix(&self.0).unwrap();
            let parts: Vec<_> = rest.iter().map(|x| x.to_string_lossy()).collect();
            parts.join("/")
        };
        all.iter().map(name).collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The folder of the engine's copies is doze's where there is an engine.
fn here(mut made: Vec<&str>) -> Vec<&str> {
    made.retain(|m| cfg!(unix) || *m != "containers/engine");
    made
}

fn full(tag: &str) -> Home {
    let h = Home::new(tag);
    h.project("shop-1");
    h.file(&["containers", "data", "FORMAT"]);
    h.file(&["my-notes.txt"]);
    // Empty ones are told by their names.
    for own in [
        "shared/names-off",
        "containers/engine/state.json",
        "containers/default-socket.json",
        "ca/.lock",
        "names.json",
        "modules/doze/kafka/0.2.1-aarch64-apple-darwin.lock",
        "update.json",
    ] {
        if own.starts_with("containers/engine") && cfg!(windows) {
            continue;
        }
        h.empty(own);
    }
    h
}

#[test]
fn what_is_still_needed_stays_and_data_is_never_doze_s_own_file() {
    let h = full("keep");
    let rows = [
        (
            Keep::default(),
            vec![
                "ca",
                "containers/default-socket.json",
                "containers/engine",
                "modules",
                "update.json",
                "names.json",
            ],
            true,
        ),
        (
            Keep {
                ca: true,
                ..Keep::default()
            },
            vec![
                "containers/default-socket.json",
                "containers/engine",
                "modules",
                "update.json",
                "names.json",
            ],
            true,
        ),
        (
            Keep {
                names: true,
                ..Keep::default()
            },
            vec![
                "containers/default-socket.json",
                "containers/engine",
                "modules",
                "update.json",
            ],
            true,
        ),
        (
            Keep {
                engine: true,
                ..Keep::default()
            },
            vec!["ca", "modules", "update.json", "names.json"],
            false,
        ),
        (
            Keep {
                names: true,
                engine: true,
                ..Keep::default()
            },
            vec!["modules", "update.json"],
            false,
        ),
    ];
    for (keep, made, engine) in rows {
        let f = Files::look(&h.0, keep);
        assert_eq!(h.names(&f.made), here(made), "{keep:?}");
        assert_eq!(f.engine.is_some(), engine, "{keep:?}");
        assert!(f.projects.is_some() && !f.no_data(), "{keep:?}");
        assert_eq!(h.names(&f.unknown), ["my-notes.txt"], "{keep:?}");
    }
}

#[test]
fn only_the_projects_a_yes_was_given_for_go_and_none_that_runs() {
    let h = Home::new("projects");
    for p in ["gone-1", "late-1", "runs-1"] {
        h.project(p);
    }
    h.file(&["projects", "runs-1", "run", "doze.daemon.lock"]);
    // What is no project's stays without a word: the list has it by its name.
    h.file(&["projects", "novel", "draft"]);
    let at = h.0.join("projects");
    let lock = std::fs::File::options()
        .write(true)
        .open(at.join("runs-1/run/doze.daemon.lock"))
        .unwrap();
    lock.lock().unwrap();
    let agreed = [at.join("gone-1"), at.join("runs-1")];
    let r = remove_projects(&at, &agreed, &[]);
    assert!(r.left.is_empty() && !r.all(), "{r:?}");
    assert_eq!(h.names(&r.new), ["projects/late-1"]);
    assert_eq!(h.names(&r.in_use), ["projects/runs-1"]);
    let left = [at.join("late-1"), at.join("novel"), at.join("runs-1")];
    assert_eq!(names_in(&at), left);
    for p in ["late-1", "runs-1"] {
        assert!(at.join(p).join("clusters/db/data").is_file(), "{p}");
    }
    drop(lock);
    let f = Files::look(&h.0, Keep::default());
    assert_eq!(f.unknown, [at.join("novel")]);
    assert!(remove_projects(&at, &f.each_project, &[]).all());
    assert_eq!(names_in(&at), [at.join("novel")]);
    assert!(remove(&f.unknown).is_empty());
    assert!(remove_projects(&at, &[], &[]).all());
    assert!(!at.exists());
}

#[test]
fn without_data_everything_is_doze_s_own() {
    let h = Home::new("bare");
    h.empty("shared/names-off");
    if cfg!(unix) {
        h.empty("containers/engine/state.json");
    }
    std::fs::create_dir_all(h.0.join("projects")).unwrap();
    let f = Files::look(&h.0, Keep::default());
    assert!(f.no_data(), "{f:?}");
    assert_eq!(
        h.names(&f.made),
        here(vec!["containers/engine", "projects", "shared"])
    );
    assert!(remove_made(&h.0, &f.made).is_empty());
    remove_empty(&h.0);
    assert!(!h.0.exists());
    assert_eq!(Files::look(&h.0, Keep::default()), Files::default());
}

#[test]
fn what_is_gone_is_no_failure_and_a_size_counts_every_file() {
    let h = full("gone");
    let gone = h.0.join("nothing-here");
    assert!(remove([&gone]).is_empty());
    assert!(size(&h.0.join("projects")) > 0);
    assert_eq!(size(&gone), 0);
}

/// A link in the home goes as a link: what it leads to is not doze's.
#[cfg(unix)]
#[test]
fn a_link_is_not_followed() {
    let h = Home::new("link");
    let other = Home::new("link-to");
    other.file(&["precious"]);
    std::os::unix::fs::symlink(&other.0, h.0.join("modules")).unwrap();
    let f = Files::look(&h.0, Keep::default());
    assert!(remove_made(&h.0, &f.made).is_empty());
    assert!(!h.0.join("modules").exists());
    assert!(other.0.join("precious").is_file());
}

/// What a deletion of doze's that was cut short left of a project's folder goes with the projects.
#[test]
fn what_is_left_of_a_deleted_project_is_doze_s() {
    let h = Home::new("remnant");
    h.file(&[
        "projects",
        "shop-1a2b3c4d.deleted-1",
        "clusters",
        "db",
        "data",
    ]);
    h.file(&["projects", "letters", "l"]);
    let f = Files::look(&h.0, Keep::default());
    assert_eq!(
        h.names(&f.each_project),
        ["projects/shop-1a2b3c4d.deleted-1"]
    );
    assert_eq!(h.names(&f.unknown), ["projects/letters"]);
}

/// What a move of data that was stopped half way wrote down: a file, beside the projects' folders.
#[test]
fn the_plan_of_a_move_is_doze_s() {
    let h = Home::new("plan");
    h.file(&["projects", "shop-1a2b3c4d.moving"]);
    h.file(&["projects", "letters.moving", "l"]);
    let f = Files::look(&h.0, Keep::default());
    assert_eq!(h.names(&f.each_project), ["projects/shop-1a2b3c4d.moving"]);
    assert_eq!(h.names(&f.unknown), ["projects/letters.moving"]);
}
