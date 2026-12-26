//! Where the backups of a project are: `<doze home>/backups/<stack>/`, by its stack's name, so that a fresh clone in
//! another folder finds them; and which is which, by their names.
//!
//! | Name                                  | What                                                                |
//! |---------------------------------------|---------------------------------------------------------------------|
//! | `2026-12-26-141502.tar`               | a backup somebody asked for; kept until somebody deletes it         |
//! | `before-restore-2026-12-26-150010.tar`| what the last restore replaced; the next restore puts its own there |
//! | `….tar.part`                          | one being written, or left by a doze that was killed                |

use crate::opened::Opened;
use doze_order::Order;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const BEFORE: &str = "before-restore-";
/// One that nothing was written to for so long has nobody who writes it.
const LEFT_AFTER: Duration = Duration::from_secs(600);

/// The folder of the backups of the stack `stack`.
#[must_use]
pub fn folder(home: &Path, stack: &str) -> PathBuf {
    home.join("backups").join(stack)
}

/// It made, for this person alone, and what a killed doze left in it gone.
///
/// # Errors
/// It cannot be made.
pub fn made(home: &Path, stack: &str) -> io::Result<PathBuf> {
    doze_os::fs::private_dir(&home.join("backups"))?;
    let dir = folder(home, stack);
    doze_os::fs::private_dir(&dir)?;
    for e in std::fs::read_dir(&dir)?.flatten() {
        let path = e.path();
        let old = || e.metadata().ok()?.modified().ok()?.elapsed().ok();
        if path.extension().is_some_and(|x| x == "part") && old().is_some_and(|o| o > LEFT_AFTER) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(dir)
}

/// A free name in `dir` for one taken at `stamp`; `before`: it is what a restore replaces.
#[must_use]
pub fn name(dir: &Path, stamp: &str, before: bool) -> PathBuf {
    let first = if before { BEFORE } else { "" };
    let named = |n: u32| match n {
        1 => dir.join(format!("{first}{stamp}.tar")),
        n => dir.join(format!("{first}{stamp}-{n}.tar")),
    };
    let taken = |p: &PathBuf| p.exists() || p.with_extension("tar.part").exists();
    let mut n = 1;
    while taken(&named(n)) {
        n += 1;
    }
    named(n)
}

/// One that is there.
#[derive(Debug)]
pub struct Found {
    pub path: PathBuf,
    /// Its bytes on the disk.
    pub bytes: u64,
    pub before_restore: bool,
    /// Or why it is none.
    pub opened: Result<Opened, String>,
}

/// Those of the stack `stack`, the newest first.
///
/// # Errors
/// The folder is there and cannot be read.
pub fn all(home: &Path, stack: &str) -> io::Result<Vec<Found>> {
    let dir = match std::fs::read_dir(folder(home, stack)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        dir => dir?,
    };
    let mut all = Vec::new();
    for e in dir {
        let path = e?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !name.ends_with(".tar") {
            continue;
        }
        all.push(Found {
            bytes: std::fs::metadata(&path).map_or(0, |m| m.len()),
            before_restore: name.starts_with(BEFORE),
            opened: Opened::at(&path),
            path,
        });
    }
    // The names begin with the time, or with one word and then the time.
    let when = |f: &Found| {
        let name = f.path.file_stem().unwrap_or_default().to_string_lossy();
        name.trim_start_matches(BEFORE).to_owned()
    };
    all.order_by(|a, b| when(b).cmp(&when(a)));
    Ok(all)
}

/// Deletes what earlier restores replaced, once `newest` is what the last one did.
pub fn drop_older(home: &Path, stack: &str, newest: &Path) {
    let Ok(dir) = std::fs::read_dir(folder(home, stack)) else {
        return;
    };
    for path in dir.flatten().map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with(BEFORE) && name.ends_with(".tar") && path != newest {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_is_first_and_only_the_last_way_back_is_kept() {
        let home = std::env::temp_dir().join(format!("dz-shelf-{}", std::process::id()));
        let dir = made(&home, "shop").unwrap();
        assert!(all(&home, "other").unwrap().is_empty());
        for n in ["2026-01-02-000000", "2026-01-01-000000"] {
            std::fs::write(name(&dir, n, false), "").unwrap();
        }
        assert_eq!(
            name(&dir, "2026-01-02-000000", false),
            dir.join("2026-01-02-000000-2.tar")
        );
        let (old, new) = (
            name(&dir, "2026-01-01-120000", true),
            name(&dir, "2026-01-03-000000", true),
        );
        std::fs::write(&old, "").unwrap();
        std::fs::write(&new, "").unwrap();
        std::fs::write(dir.join("x.tar.part"), "").unwrap();
        let names = |all: Vec<Found>| -> Vec<String> {
            let name = |f: Found| f.path.file_stem().unwrap().to_string_lossy().into_owned();
            all.into_iter().map(name).collect()
        };
        assert_eq!(
            names(all(&home, "shop").unwrap()),
            [
                "before-restore-2026-01-03-000000",
                "2026-01-02-000000",
                "before-restore-2026-01-01-120000",
                "2026-01-01-000000",
            ]
        );
        drop_older(&home, "shop", &new);
        assert!(!old.exists() && new.exists() && dir.join("2026-01-01-000000.tar").exists());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
