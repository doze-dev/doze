//! The folder of the engine's images, volumes and containers: which of what is in it the engine wrote. `DOZE_CONTAINERS_DATA`
//! may name any folder, so what else is there is somebody else's, and stays.

use doze_order::Order as _;
use doze_os::fs::{FINDER, no_disk_in, remove_whole};
use std::io;
use std::path::{Path, PathBuf};

/// What the engine writes right in it, in the order it goes. Its format, which tells whose the folder is, goes last.
const ITS: [&str; 9] = [
    ".FORMAT.new",
    "host",
    "logs",
    "probe",
    "store",
    "vm",
    "layers",
    "state",
    "FORMAT",
];

/// Whether `data` is one: its format is written first, and its folders say it where that is not. One that cannot be looked
/// into is taken for it.
#[must_use]
pub fn is_it(data: &Path) -> bool {
    data.join("FORMAT").is_file()
        || ["layers", "state"].iter().all(|d| data.join(d).is_dir())
        || std::fs::read_dir(data).is_err()
}

/// What of `data` is somebody else's. Nothing is looked through behind a link.
#[must_use]
pub fn not_its(data: &Path) -> Vec<PathBuf> {
    let link = std::fs::symlink_metadata(data).is_ok_and(|m| m.is_symlink());
    let mut all: Vec<PathBuf> = std::fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !link && !(e.file_name() == FINDER || ITS.iter().any(|n| e.file_name() == *n)))
        .map(|e| e.path())
        .collect();
    all.order();
    all
}

/// Deletes the engine's part of `data`, and the folder once it is empty; a link goes as a link. A folder with a disk mounted
/// in it stays whole, and so does one that is not the engine's. Given back: what of it is somebody else's.
///
/// # Errors
/// What could not be deleted, and why.
pub fn delete(data: &Path) -> Result<Vec<PathBuf>, (PathBuf, io::Error)> {
    let failed = |at: &Path, e: io::Error| match e.kind() {
        io::ErrorKind::NotFound => Ok(()),
        _ => Err((at.to_owned(), e)),
    };
    let meta = match std::fs::symlink_metadata(data) {
        Ok(meta) => meta,
        Err(e) => return failed(data, e).map(|()| Vec::new()),
    };
    if meta.is_symlink() {
        std::fs::remove_file(data).or_else(|e| failed(data, e))?;
        return Ok(Vec::new());
    }
    no_disk_in(data).map_err(|e| (data.to_owned(), e))?;
    let empty = std::fs::read_dir(data).is_ok_and(|mut all| all.next().is_none());
    if !empty && !is_it(data) {
        return Ok(vec![data.to_owned()]);
    }
    for name in [FINDER].iter().chain(&ITS) {
        let at = data.join(name);
        remove_whole(&at).or_else(|e| failed(&at, e))?;
    }
    let theirs = not_its(data);
    if theirs.is_empty() {
        std::fs::remove_dir(data).or_else(|e| failed(data, e))?;
    }
    Ok(theirs)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_what_the_engine_wrote_goes() {
        let at = std::env::temp_dir().join(format!("dz-engine-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        assert!(delete(&at).unwrap().is_empty(), "none is no failure");
        std::fs::create_dir_all(at.join("store/blobs")).unwrap();
        std::fs::write(at.join("photo.jpg"), "mine").unwrap();
        // A folder that somebody named, and no engine ever wrote to.
        assert_eq!(delete(&at).unwrap(), std::slice::from_ref(&at));
        assert!(at.join("store/blobs").is_dir());
        std::fs::write(at.join("FORMAT"), "2").unwrap();
        for _ in 0..2 {
            assert_eq!(not_its(&at), [at.join("photo.jpg")]);
        }
        assert_eq!(delete(&at).unwrap(), [at.join("photo.jpg")]);
        assert!(!at.join("store").exists() && at.join("photo.jpg").is_file());
        std::fs::remove_file(at.join("photo.jpg")).unwrap();
        assert!(delete(&at).unwrap().is_empty() && !at.exists());
    }
}
