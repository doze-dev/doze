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

fn full(tag: &str) -> Home {
    let h = Home::new(tag);
    h.file(&["projects", "shop-1", "clusters", "db", "data"]);
    h.file(&["shared", "doze.hcl"]);
    h.file(&["containers", "data", "disk.img"]);
    h.file(&["containers", "engine", "state.json"]);
    h.file(&["containers", "default-socket.json"]);
    h.file(&["ca", "root.crt"]);
    h.file(&["names.json"]);
    h.file(&["modules", "kafka", "doze-kafka"]);
    h.file(&["update.json"]);
    h.file(&["my-notes.txt"]);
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
                "names.json",
                "update.json",
            ],
            true,
        ),
        (
            Keep {
                names: true,
                engine: false,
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
                names: false,
                engine: true,
            },
            vec!["ca", "modules", "names.json", "update.json"],
            false,
        ),
        (
            Keep {
                names: true,
                engine: true,
            },
            vec!["modules", "update.json"],
            false,
        ),
    ];
    for (keep, made, engine) in rows {
        let f = Files::look(&h.0, keep);
        assert_eq!(h.names(&f.made), made, "{keep:?}");
        assert_eq!(f.engine.is_some(), engine, "{keep:?}");
        assert!(f.projects.is_some() && !f.no_data(), "{keep:?}");
        assert_eq!(h.names(&f.unknown), ["my-notes.txt"], "{keep:?}");
    }
}

#[test]
fn a_file_doze_does_not_know_goes_only_from_the_persons_own_home() {
    let h = full("unknown");
    let f = Files::look(&h.0, Keep::default());
    let named = |whole| {
        let all: Vec<PathBuf> = f.data(whole).into_iter().cloned().collect();
        h.names(&all)
    };
    assert_eq!(named(false), ["projects", "shared", "containers/data"]);
    assert_eq!(
        named(true),
        ["projects", "shared", "containers/data", "my-notes.txt"]
    );
}

#[test]
fn without_data_everything_is_doze_s_own() {
    let h = Home::new("bare");
    h.file(&["shared", "names-off"]);
    h.file(&["containers", "engine", "state.json"]);
    std::fs::create_dir_all(h.0.join("projects")).unwrap();
    let f = Files::look(&h.0, Keep::default());
    assert!(f.no_data(), "{f:?}");
    assert_eq!(h.names(&f.made), ["containers", "projects", "shared"]);
    assert!(remove(&f.made).is_empty());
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
    assert!(remove(&f.made).is_empty());
    assert!(!h.0.join("modules").exists());
    assert!(other.0.join("precious").is_file());
}
