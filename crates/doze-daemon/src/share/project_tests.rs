//! Which project asks, and when one is gone.
#![allow(clippy::unwrap_used)]

use super::*;
use std::path::PathBuf;

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("dzd-project-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shop")).unwrap();
        Folder(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn asks(name: &str, dir: &str) -> Result<ShareProject, String> {
    who(&ShareProject {
        name: name.into(),
        dir: dir.into(),
    })
}

#[cfg(unix)]
#[test]
fn a_link_to_the_same_folder_is_the_same_project() {
    let f = Folder::new("link");
    std::os::unix::fs::symlink(f.path("shop"), f.path("link")).unwrap();
    let one = asks("shop", &f.path("shop")).unwrap();
    assert_eq!(asks("shop", &f.path("link")).unwrap(), one);
    // One that is not there is what it is called.
    assert_eq!(asks("x", &f.path("no")).unwrap().dir, f.path("no"));
}

#[test]
fn who_asks_has_a_name_and_a_whole_path() {
    for (name, dir) in [
        ("", "/x"),
        ("a\nb", "/x"),
        ("shop", "code/shop"),
        ("shop", ""),
    ] {
        assert!(asks(name, dir).is_err(), "{name:?} {dir:?}");
    }
}

#[test]
fn a_folder_that_is_deleted_or_moved_is_gone() {
    let f = Folder::new("gone");
    assert!(!gone(&f.path("shop")));
    std::fs::rename(f.path("shop"), f.path("shop-2")).unwrap();
    assert!(gone(&f.path("shop")) && !gone(&f.path("shop-2")));
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_looked_at_may_be_there() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::new("closed");
    let shut = |mode| {
        std::fs::set_permissions(f.path("shop"), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    shut(0o000);
    let inner = f.path("shop/inner");
    // Root looks everywhere.
    let looks = Path::new(&inner).try_exists().is_ok();
    let is_gone = gone(&inner);
    shut(0o755);
    assert_eq!(is_gone, looks);
}
