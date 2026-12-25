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

/// Whether a daemon started with `path` is that one.
#[must_use]
pub fn is_config(home: &Path, path: &Path) -> bool {
    path == config(home)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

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
