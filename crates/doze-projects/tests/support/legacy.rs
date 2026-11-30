//! The machine the legacy-folder tests build: a doze home, project folders, and old state folders.
#![allow(dead_code, clippy::unwrap_used)]

use doze_projects::StackKey;
use doze_projects::legacy;
use std::path::{Path, PathBuf};

/// A machine: a doze home, and project folders under `code`.
pub(crate) struct Machine {
    _root: tempfile::TempDir,
    pub(crate) home: PathBuf,
    pub(crate) code: PathBuf,
}

pub(crate) fn machine() -> Machine {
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
pub(crate) fn project(m: &Machine, name: &str) -> PathBuf {
    let dir = m.code.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doze.hcl"), "").unwrap();
    dir
}

/// A legacy state folder `slug` whose record names `config`, with a file of data in it.
pub(crate) fn legacy_folder(m: &Machine, slug: &str, config: &Path) -> StackKey {
    let key = StackKey::new(m.home.join("projects").join(slug));
    doze_projects::update(key.dir(), |p| p.config = config.display().to_string()).unwrap();
    std::fs::write(key.dir().join("data"), "kept").unwrap();
    key
}

/// The legacy slug of `-c <dir>` (a): the folder's parent's.
pub(crate) fn parent_slug(dir: &Path) -> String {
    let slugs = legacy::legacy_slugs(dir);
    let want = doze_projects::slug(&dir.parent().unwrap().join("x"));
    assert!(slugs.contains(&want), "{slugs:?} lacks {want}");
    want
}
