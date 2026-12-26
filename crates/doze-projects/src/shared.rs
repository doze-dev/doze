//! The name no project's stack may have: the containers that projects share have their addresses under it
//! (`postgres-18.shared.doze`). This is the one place that knows it.

use crate::StackKey;
use std::path::{Path, PathBuf};

/// `shared`.
pub const NAME: &str = "shared";

/// What stands for a doze.hcl of doze's own daemon for the containers projects share, under the doze home `home`: it is
/// started with this path as any stack's daemon is with its file. There is no such file, and one that is there is not
/// read.
#[must_use]
pub fn config(home: &Path) -> PathBuf {
    home.join(NAME).join("doze.hcl")
}

/// The file that keeps that daemon's containers off `.doze` names, on 127.0.0.1 alone. What is in it is not read.
///
/// It is for tests and proofs only: they must not reach the machine's own names service. No command of doze writes it, and
/// it is no setting. Names are on otherwise, whatever the environment of the project that starts the daemon says.
#[must_use]
pub fn names_off(home: &Path) -> PathBuf {
    home.join(NAME).join("names-off")
}

/// Where that daemon keeps its record, its log and its control socket, as any stack's does.
#[must_use]
pub fn key(home: &Path) -> StackKey {
    StackKey::for_config(home, &config(home))
}

/// Whether the project folder `dir` is there with no doze.hcl in it, by that name or another. It may have one again: on
/// another git branch, or once somebody puts it back. One that cannot be looked into is taken to have it.
#[must_use]
pub fn without_file(dir: &Path) -> bool {
    let is_hcl = |e: std::io::Result<std::fs::DirEntry>| {
        e.map_or(true, |e| {
            Path::new(&e.file_name())
                .extension()
                .is_some_and(|x| x == "hcl")
        })
    };
    std::fs::read_dir(dir).is_ok_and(|mut all| !all.any(is_hcl))
}

/// The same of the project `name`, for a person; `None` when it has one.
#[must_use]
pub fn no_file(name: &str, dir: &str) -> Option<String> {
    without_file(Path::new(dir)).then(|| format!("{name}'s folder {dir} has no doze.hcl now"))
}

/// The file, in that daemon's state folder, that says which containers projects share and which projects those are. There
/// is no other record of it.
pub const RECORD: &str = "shares.json";

/// Whether a daemon started with `path` is that one, however `path` and `home` are spelled.
#[must_use]
pub fn is_config(home: &Path, path: &Path) -> bool {
    let asked = config(home);
    path == asked || place(path) == place(&asked)
}

/// Whether the state folder `dir` is that daemon's: the one this home has it in, or, whatever its name, one with the
/// record in it. It has no `project.json`, and is no project's that doze forgot: nothing may delete it.
#[must_use]
pub fn is_state(home: &Path, dir: &Path) -> bool {
    let kept = |home: &Path| place(key(home).dir());
    // One that cannot be looked at is taken to have it.
    dir.join(RECORD).try_exists().unwrap_or(true)
        || [kept(home), kept(&place(home))].contains(&place(dir))
}

/// Where `path` is, its links followed as far as it is there: `<home>/shared/doze.hcl` is not, and `/var` is
/// `/private/var` on a Mac all the same.
fn place(path: &Path) -> PathBuf {
    let path = crate::paths::absolute(path);
    let there = path.ancestors().find_map(|p| {
        let real = std::fs::canonicalize(p).ok()?;
        Some(real.join(path.strip_prefix(p).ok()?))
    });
    // `join("")` leaves a slash at the end, which is no part of a path.
    there.map_or_else(|| path.clone(), |p| p.components().collect())
}

/// The daemons that run under `home` for a project's stack: all but that one.
#[must_use]
pub fn stacks_running(home: &Path) -> Vec<crate::Running> {
    let mut all = crate::running(home);
    all.retain(|r| !is_state(home, r.key.dir()));
    all
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A home reached through a link, as `/var` is on a Mac, and each way to spell it.
    #[cfg(unix)]
    #[test]
    fn its_config_and_folder_are_known_however_they_are_spelled() {
        let tmp = tempfile::tempdir().unwrap();
        // The folder of the temporary files is behind a link itself on a Mac.
        let at = std::fs::canonicalize(tmp.path()).unwrap();
        let (real, link) = (at.join("real"), at.join("link"));
        std::fs::create_dir_all(real.join("projects")).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let slash = PathBuf::from(format!("{}/", link.display()));
        let up = real.join("projects/..");
        for home in [&real, &link, &slash, &up] {
            for its in [&real, &link, &slash, &up] {
                assert!(is_config(home, &config(its)), "{home:?} {its:?}");
            }
            // Its folder is named after the spelling the daemon was started with.
            for its in [&real, home] {
                let slug = key(its).slug();
                for at in [&real, &link] {
                    let dir = at.join("projects").join(&slug);
                    assert!(is_state(home, &dir), "{home:?} {dir:?}");
                }
            }
            for not in ["shared", "shop/doze.hcl", "shared/other.hcl"] {
                assert!(!is_config(home, &home.join(not)), "{not}");
            }
            assert!(!is_state(home, &real.join("projects/shop-1")));
        }
    }

    #[test]
    fn a_folder_with_the_record_in_it_is_its_whatever_the_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("projects/shop-1");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_state(tmp.path(), &dir));
        std::fs::write(dir.join(RECORD), "").unwrap();
        assert!(is_state(tmp.path(), &dir));
    }

    #[test]
    fn it_is_not_among_the_stacks_that_run() {
        let home = tempfile::tempdir().unwrap();
        let shop = StackKey::for_config(home.path(), &home.path().join("shop/doze.hcl"));
        for key in [&shop, &key(home.path())] {
            std::fs::create_dir_all(key.run_dir()).unwrap();
            std::fs::write(key.socket(), "").unwrap();
        }
        assert_eq!(crate::running(home.path()).len(), 2);
        let stacks: Vec<StackKey> = stacks_running(home.path())
            .into_iter()
            .map(|r| r.key)
            .collect();
        assert_eq!(stacks, [shop]);
    }

    #[test]
    fn a_folder_has_no_doze_hcl_only_when_it_can_be_seen_to_have_none() {
        let dir = std::env::temp_dir().join(format!("dz-no-file-{}", std::process::id()));
        let said = || no_file("shop", &dir.to_string_lossy());
        assert_eq!(said(), None, "it is not there at all");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("README.md"), "").unwrap();
        let folder = dir.display();
        assert_eq!(
            said(),
            Some(format!("shop's folder {folder} has no doze.hcl now"))
        );
        for name in ["doze.hcl", "other.hcl"] {
            std::fs::write(dir.join(name), "").unwrap();
            assert_eq!(said(), None, "{name}");
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
