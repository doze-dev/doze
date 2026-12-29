//! A file that a person writes and doze writes too, such as doze.hcl: there may be no copy of it, and an editor may save
//! it at any moment.

use std::io::{self, Write as _};
use std::path::Path;

/// Writes the new file `path`; an error of the kind [`io::ErrorKind::AlreadyExists`] when there is one by now, which stays
/// as it is.
///
/// # Errors
/// It is there, or cannot be written. Then nothing of it is left.
pub fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut new = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    new.write_all(bytes)
        .and_then(|()| new.sync_all())
        .inspect_err(|_| {
            let _ = std::fs::remove_file(path);
        })
}

/// Puts `bytes` in the place of `was`, which was read from `file`, whole or not at all. A link stays one, and nobody can read
/// the new file, not for a moment, who could not read the old one.
///
/// # Errors
/// It cannot be written; or it holds something else than `was` by now, which is of the kind
/// [`io::ErrorKind::ResourceBusy`]. The file is as it was.
pub fn replace(file: &Path, was: &[u8], bytes: &[u8]) -> io::Result<()> {
    let file = std::fs::canonicalize(file)?;
    let mut beside = file.file_name().unwrap_or_default().to_owned();
    beside.push(format!(".doze-{}", std::process::id()));
    let beside = file.with_file_name(beside);
    let written = || {
        // One that a person may not write is not replaced either, though the folder would allow it.
        drop(std::fs::OpenOptions::new().write(true).open(&file)?);
        let mut new = beside_it(&beside, &std::fs::metadata(&file)?.permissions())?;
        new.write_all(bytes)?;
        new.sync_all()?;
        drop(new);
        // Last, so that hardly any time is left in which a save would be lost.
        if std::fs::read(&file)? != was {
            let why = "it was saved again meanwhile, and stays as it is";
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, why));
        }
        std::fs::rename(&beside, &file)
    };
    // What a doze that was killed left there.
    let _ = std::fs::remove_file(&beside);
    written().inspect_err(|_| {
        let _ = std::fs::remove_file(&beside);
    })
}

/// A new file that has `like` before anything is in it.
fn beside_it(path: &Path, like: &std::fs::Permissions) -> io::Result<std::fs::File> {
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        how.mode(like.mode() & 0o777);
    }
    let new = how.open(path)?;
    // What the umask took away.
    new.set_permissions(like.clone())?;
    Ok(new)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let all = std::fs::read_dir(dir).unwrap();
        all.map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_new_file_takes_nobodys_place() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        create_new(&file, b"mine").unwrap();
        let e = create_new(&file, b"doze's").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&file).unwrap(), b"mine");
    }

    #[test]
    fn what_was_saved_meanwhile_stays() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        std::fs::write(&file, "saved").unwrap();
        let e = replace(&file, b"read", b"new").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(std::fs::read(&file).unwrap(), b"saved");
        replace(&file, b"saved", b"new").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(names(t.path()), ["doze.hcl"], "nothing is left beside it");
    }

    /// From its first moment, not once it is written.
    #[cfg(unix)]
    #[test]
    fn the_new_file_is_never_more_open_than_the_old_one() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let t = tempfile::tempdir().unwrap();
        for like in [0o600, 0o640, 0o644, 0o666] {
            let path = t.path().join("new");
            beside_it(&path, &std::fs::Permissions::from_mode(like)).unwrap();
            assert_eq!(mode(&path), like);
            std::fs::remove_file(&path).unwrap();
            let file = t.path().join("doze.hcl");
            std::fs::write(&file, "old").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(like)).unwrap();
            replace(&file, b"old", b"new").unwrap();
            assert_eq!(mode(&file), like);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_one_and_a_read_only_file_as_it_is() {
        use std::os::unix::fs::PermissionsExt as _;
        let t = tempfile::tempdir().unwrap();
        let (real, link) = (t.path().join("shared.hcl"), t.path().join("doze.hcl"));
        std::fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink("shared.hcl", &link).unwrap();
        replace(&link, b"old", b"new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"new");
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o444)).unwrap();
        // Root may write any file.
        if std::fs::OpenOptions::new().write(true).open(&real).is_err() {
            assert!(replace(&link, b"new", b"newer").is_err());
            assert_eq!(std::fs::read(&real).unwrap(), b"new");
        }
    }
}
