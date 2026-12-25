#![allow(clippy::unwrap_used)]

use super::super::ContainerPlanner;
use super::*;

const SHOP: &str = "stack = \"shop\"\ncontainer \"db\" {\n  image = \"postgres:17\"\n}\n";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("dzns-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("home")).unwrap();
        Scratch(d)
    }

    /// The folder `name` with this doze.hcl.
    fn project(&self, name: &str, src: &str) -> PathBuf {
        let dir = self.0.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("doze.hcl"), src).unwrap();
        dir
    }

    /// The record `doze up` leaves of the project in `dir`, last run as the stack `name`.
    fn started(&self, dir: &Path, name: &str) {
        let config = dir.join("doze.hcl");
        let key = doze_projects::StackKey::for_config(&self.0.join("home"), &config);
        // By the folder as spelled, so a link to a project has a record of its own here.
        let record = key.dir().with_file_name(dir.file_name().unwrap());
        doze_projects::update(&record, |p| {
            p.config = config.to_string_lossy().into_owned();
            p.name = name.to_owned();
        })
        .unwrap();
    }

    /// Why a reset of db in `dir` is refused.
    fn refused(&self, dir: &Path) -> Option<String> {
        let cfg = read(&dir.join("doze.hcl"), &self.0.join("home")).unwrap();
        let i = cfg.instance("db").unwrap();
        let p = ContainerPlanner::new(&cfg, i, "doze".into()).unwrap();
        ContainerPlanner {
            dir: dir.to_path_buf(),
            ..p
        }
        .not_to_reset()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The table: what the other folder holds, and whether it shares db with this one.
#[test]
fn another_folder_with_the_same_stack_and_container_refuses_the_reset() {
    let renamed = SHOP.replace("\"shop\"", "\"shop-two\"");
    let app = "stack = \"shop\"\napp \"db\" {\n  run = \"true\"\n}\n";
    let paused = SHOP.replace("17\"", "17\"\n  enabled = false");
    for (what, src, ran_as, shares) in [
        ("the same stack and container", SHOP, "shop", true),
        ("the same, disabled", paused.as_str(), "shop", true),
        ("the same, renamed since it ran", SHOP, "old", true),
        (
            "the same, on a branch without db",
            "stack = \"shop\"\n",
            "shop",
            true,
        ),
        (
            "a new name it has not run under",
            renamed.as_str(),
            "shop",
            true,
        ),
        (
            "a name of its own that it has run under",
            renamed.as_str(),
            "shop-two",
            false,
        ),
        ("db is no container there now", app, "shop", true),
        (
            "db is no container there, and it ran as other",
            app,
            "other",
            false,
        ),
        (
            "a doze.hcl that does not read, last run as shop",
            "stack = ",
            "shop",
            true,
        ),
        (
            "a doze.hcl that does not read, last run as other",
            "stack = ",
            "other",
            false,
        ),
    ] {
        let s = Scratch::new("table");
        let here = s.project("here", SHOP);
        s.started(&here, "shop");
        assert_eq!(s.refused(&here), None, "{what}: alone");
        let other = s.project("other", src);
        assert_eq!(s.refused(&here), None, "{what}: never started, not known");
        s.started(&other, ran_as);
        let why = s.refused(&here);
        assert_eq!(why.is_some(), shares, "{what}: {why:?}");
        if let Some(why) = why {
            assert!(
                why.contains(&*other.to_string_lossy())
                    && why.contains("`stack = \"…\"`")
                    && why.contains("no longer sees the data it has now"),
                "{what}: {why}"
            );
        }
    }
}

/// A folder moved after it ran leaves a record whose doze.hcl is gone: what it made is still its own.
#[test]
fn a_folder_that_was_moved_is_not_another() {
    let s = Scratch::new("moved");
    let before = s.project("before", SHOP);
    s.started(&before, "shop");
    let after = s.0.join("after");
    std::fs::rename(&before, &after).unwrap();
    s.started(&after, "shop");
    assert_eq!(s.refused(&after), None);
}

/// A link to the folder, and the folder spelled another way, are the folder.
#[cfg(unix)]
#[test]
fn the_same_folder_spelled_another_way_is_not_another() {
    let s = Scratch::new("link");
    let here = s.project("here", SHOP);
    s.started(&here, "shop");
    let link = s.0.join("link");
    std::os::unix::fs::symlink(&here, &link).unwrap();
    s.started(&link, "shop");
    assert_eq!(s.refused(&here), None);
    assert_eq!(s.refused(&link), None);
    assert_eq!(s.refused(&s.0.join("home/../here")), None);
}
