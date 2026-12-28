//! A backup or a restore in a doze home, wherever its file goes, against the uninstall that would delete what it copies.
//! Each says that it is there first and looks for the other then, so of two that begin at once one sees the other.
//!
//! | In `<doze home>/locks` | Held by                                                                      |
//! |------------------------|------------------------------------------------------------------------------|
//! | `backup.lock`          | every backup and restore together, from before it stops anything until it is done |
//! | `uninstall.lock`       | what takes doze, its data or the container engine away, alone                |
//!
//! The system lets go of a lock when its program ends, however it ends, so one that was killed is in nobody's way. The files
//! stay, and are empty.

use crate::fs::{Lock, held, open_lock_to_look, try_lock, try_lock_shared};
use std::fs::TryLockError;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The names of the two, in `<doze home>/locks`, and of the one that whoever renames a state folder has (`doze-projects`'
/// `moves`).
pub const LOCKS: [&str; 3] = ["backup.lock", "uninstall.lock", "moves.lock"];

fn copies(home: &Path) -> PathBuf {
    home.join("locks/backup.lock")
}

fn leaves(home: &Path) -> PathBuf {
    home.join("locks/uninstall.lock")
}

/// Held by a backup or a restore for as long as it works; `None`: the data is being deleted.
///
/// # Errors
/// It cannot be held, so nobody would know of the copy, or it cannot be told.
pub fn begin(home: &Path) -> io::Result<Option<Lock>> {
    std::fs::create_dir_all(home.join("locks"))?;
    let ours = patient(|| try_lock_shared(&copies(home)))?;
    let free = !held(&leaves(home))?;
    Ok(ours.filter(|_| free))
}

/// Held by an uninstall for as long as it works, so that no copy begins; `None`: one is under way, or another uninstall.
///
/// # Errors
/// It cannot be held.
pub fn leave(home: &Path) -> io::Result<Option<Lock>> {
    std::fs::create_dir_all(home.join("locks"))?;
    let ours = patient(|| try_lock(&leaves(home)))?;
    let free = is_free(home)?;
    Ok(ours.filter(|_| free))
}

/// Whether a backup or a restore is under way. What cannot be told may be. Nothing is written.
#[must_use]
pub fn under_way(home: &Path) -> bool {
    !matches!(is_free(home), Ok(true))
}

/// Whether nobody copies. Those who do hold the lock together: only somebody who wants it alone is in their way.
///
/// # Errors
/// It cannot be told.
pub fn is_free(home: &Path) -> io::Result<bool> {
    let free = || {
        let file = match open_lock_to_look(&copies(home)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Some(())),
            file => file?,
        };
        match file.try_lock() {
            Ok(()) => file.unlock().map(Some),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    };
    patient(free).map(|free| free.is_some())
}

/// Whoever only looks is in the way for an instant.
fn patient<T>(take: impl Fn() -> io::Result<Option<T>>) -> io::Result<Option<T>> {
    for _ in 0..5 {
        if let Some(taken) = take()? {
            return Ok(Some(taken));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    take()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn copies_go_on_together_and_nothing_is_deleted_beside_them() {
        let home = std::env::temp_dir().join(format!("dz-copying-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        assert!(!under_way(&home) && !home.exists(), "a look writes nothing");
        let one = begin(&home).unwrap().unwrap();
        let two = begin(&home).unwrap().unwrap();
        for held in [one, two] {
            assert!(under_way(&home) && leave(&home).unwrap().is_none());
            drop(held);
        }
        assert!(!under_way(&home) && copies(&home).is_file());
        let deletes = leave(&home).unwrap().unwrap();
        assert!(begin(&home).unwrap().is_none() && leave(&home).unwrap().is_none());
        assert!(!under_way(&home), "an uninstall is no copy");
        drop(deletes);
        assert!(begin(&home).unwrap().is_some());
        // One that cannot be looked at may be held.
        std::fs::remove_dir_all(home.join("locks")).unwrap();
        std::fs::write(home.join("locks"), "").unwrap();
        assert_eq!(under_way(&home), cfg!(unix));
        assert!(begin(&home).is_err() && leave(&home).is_err());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
