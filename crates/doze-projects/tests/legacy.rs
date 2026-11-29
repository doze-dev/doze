//! #186: state folders an older doze named another way, adopted only when they are this project's and idle.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

#[path = "support/legacy.rs"]
mod support;

use doze_projects::StackKey;
use doze_projects::legacy::{self, Legacy, Why};
use support::{legacy_folder, machine, parent_slug, project};

/// (a) adopted: `-c <dir>`'s old folder, named after the parent, holds this project's record.
#[test]
fn a_parent_named_folder_of_this_project_is_adopted() {
    let m = machine();
    let dir = project(&m, "shop");
    let old = legacy_folder(&m, &parent_slug(&dir), &dir.join("doze.hcl"));
    let new = StackKey::for_config(&m.home, &dir);
    let got = legacy::adopt(&m.home, &dir).unwrap();
    assert_eq!(
        got,
        Legacy::Adopted {
            from: old.dir().to_path_buf(),
            to: new.dir().to_path_buf(),
            aside: None
        }
    );
    assert_eq!(
        std::fs::read_to_string(new.dir().join("data")).unwrap(),
        "kept"
    );
    assert!(!old.dir().exists());
    assert!(
        got.line().starts_with("moved this project's state from "),
        "{}",
        got.line()
    );
}

/// (b) adopted: a symlinked spelling's old folder.
#[test]
fn a_symlink_named_folder_of_this_project_is_adopted() {
    let m = machine();
    let dir = project(&m, "shop");
    let link = m.code.join("link");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let config = link.join("doze.hcl");
    let slugs = legacy::legacy_slugs(&config);
    assert_eq!(slugs.len(), 1, "{slugs:?}");
    let old = legacy_folder(&m, &slugs[0], &config);
    let got = legacy::adopt(&m.home, &config).unwrap();
    assert!(matches!(got, Legacy::Adopted { .. }), "{got:?}");
    assert!(!old.dir().exists());
    assert!(
        StackKey::for_config(&m.home, &dir.join("doze.hcl"))
            .dir()
            .join("data")
            .exists()
    );
}

/// (a) refused: two sibling folders shared the old parent-named folder; its record names the other one.
#[test]
fn a_folder_whose_record_names_a_sibling_is_left() {
    let m = machine();
    let shop = project(&m, "shop");
    let blog = project(&m, "blog");
    let old = legacy_folder(&m, &parent_slug(&shop), &blog.join("doze.hcl"));
    let got = legacy::adopt(&m.home, &shop).unwrap();
    assert_eq!(
        got,
        Legacy::Left {
            key: old.clone(),
            why: Why::Other(blog.join("doze.hcl").display().to_string())
        }
    );
    assert!(old.dir().join("data").exists(), "not moved");
    assert!(!StackKey::for_config(&m.home, &shop).dir().exists());
    assert!(got.line().contains("not this project"), "{}", got.line());
    assert_eq!(legacy::running(&m.home, &shop), None);
}

/// Refused: this project's old folder with a daemon answering on its socket; commands talk to it there.
#[test]
fn a_folder_a_daemon_runs_from_is_left_and_found() {
    let m = machine();
    let dir = project(&m, "shop");
    let old = legacy_folder(&m, &parent_slug(&dir), &dir.join("doze.hcl"));
    std::fs::create_dir_all(old.run_dir()).unwrap();
    let _daemon = std::os::unix::net::UnixListener::bind(old.socket()).unwrap();
    let got = legacy::adopt(&m.home, &dir).unwrap();
    assert_eq!(
        got,
        Legacy::Left {
            key: old.clone(),
            why: Why::Live
        }
    );
    assert!(old.dir().join("data").exists(), "not moved");
    assert_eq!(legacy::running(&m.home, &dir), Some(old));
}

/// doctor's look: a folder whose record's project now slugs elsewhere is an orphan; the project's own is not.
#[test]
fn orphans_are_folders_whose_project_slugs_elsewhere() {
    let m = machine();
    let shop = project(&m, "shop");
    let blog = project(&m, "blog");
    let old = legacy_folder(&m, &parent_slug(&shop), &shop.join("doze.hcl"));
    let own = StackKey::for_config(&m.home, &blog.join("doze.hcl"));
    doze_projects::update(own.dir(), |p| {
        p.config = blog.join("doze.hcl").display().to_string()
    })
    .unwrap();
    let found = legacy::orphans(&m.home);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].dir, old.dir());
    assert_eq!(found[0].now, StackKey::for_config(&m.home, &shop).dir());
}
