//! #186: state folders an older doze named another way, adopted only when they are this project's and idle.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use doze_projects::StackKey;
use doze_projects::legacy::{self, Legacy, Why};
use std::path::{Path, PathBuf};

/// A machine: a doze home, and project folders under `code`.
struct Machine {
    _root: tempfile::TempDir,
    home: PathBuf,
    code: PathBuf,
}

fn machine() -> Machine {
    // Under /tmp: a control socket path has about 100 bytes, and the default temporary folder is deep on a Mac.
    let root = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let base = root.path().canonicalize().unwrap();
    let (home, code) = (base.join("home"), base.join("code"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&code).unwrap();
    Machine {
        _root: root,
        home,
        code,
    }
}

/// A project folder with a doze.hcl.
fn project(m: &Machine, name: &str) -> PathBuf {
    let dir = m.code.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doze.hcl"), "").unwrap();
    dir
}

/// A legacy state folder `slug` whose record names `config`, with a file of data in it.
fn legacy_folder(m: &Machine, slug: &str, config: &Path) -> StackKey {
    let key = StackKey::new(m.home.join("projects").join(slug));
    doze_projects::update(key.dir(), |p| p.config = config.display().to_string()).unwrap();
    std::fs::write(key.dir().join("data"), "kept").unwrap();
    key
}

/// The legacy slug of `-c <dir>` (a): the folder's parent's.
fn parent_slug(dir: &Path) -> String {
    let slugs = legacy::legacy_slugs(dir);
    let want = doze_projects::slug(&dir.parent().unwrap().join("x"));
    assert!(slugs.contains(&want), "{slugs:?} lacks {want}");
    want
}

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
            to: new.dir().to_path_buf()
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

/// The state table: every combination of (legacy folder, its record, a daemon on it), each run twice. The first run
/// gives the row's outcome; the second changes nothing (an adoption is `None` the second time, a refusal the same).
#[test]
fn adoption_by_state_and_a_second_run_is_a_no_op() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Want {
        Nothing,
        Adopted,
        Other,
        Live,
    }
    // (legacy folder, record names this project, daemon live) -> outcome
    let table = [
        ((false, false, false), Want::Nothing),
        ((true, true, false), Want::Adopted),
        ((true, false, false), Want::Other),
        ((true, true, true), Want::Live),
        ((true, false, true), Want::Other),
    ];
    for ((exists, ours, alive), want) in table {
        let m = machine();
        let dir = project(&m, "shop");
        let other = project(&m, "blog");
        let mut _daemon = None;
        if exists {
            let names = if ours { &dir } else { &other };
            let old = legacy_folder(&m, &parent_slug(&dir), &names.join("doze.hcl"));
            if alive {
                std::fs::create_dir_all(old.run_dir()).unwrap();
                _daemon = Some(std::os::unix::net::UnixListener::bind(old.socket()).unwrap());
            }
        }
        let snapshot = || {
            let mut v: Vec<String> = std::fs::read_dir(m.home.join("projects"))
                .map(|r| {
                    r.flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            v.sort();
            v
        };
        let first = legacy::adopt(&m.home, &dir);
        let got = match &first {
            None => Want::Nothing,
            Some(Legacy::Adopted { .. }) => Want::Adopted,
            Some(Legacy::Left {
                why: Why::Other(_), ..
            }) => Want::Other,
            Some(Legacy::Left { why: Why::Live, .. }) => Want::Live,
            Some(l) => panic!("{l:?}"),
        };
        assert_eq!(got, want, "row {:?}", (exists, ours, alive));
        let after_first = snapshot();
        let second = legacy::adopt(&m.home, &dir);
        match want {
            Want::Adopted | Want::Nothing => {
                assert_eq!(second, None, "row {:?}", (exists, ours, alive))
            }
            _ => assert_eq!(second, first, "row {:?}", (exists, ours, alive)),
        }
        assert_eq!(snapshot(), after_first, "the second run moved nothing");
    }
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
