//! A file that a person writes and doze writes too, such as doze.hcl: there may be no copy of it, and an editor may save
//! it at any moment.

use super::marks;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

/// Writes the new file `path`; an error of the kind [`io::ErrorKind::AlreadyExists`] when there is one by now, which stays
/// as it is. A link that leads to no file yet is written through.
///
/// # Errors
/// It is there, or cannot be written. Then nothing of it is left.
pub fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let at = led_to(path)?;
    let made = OpenOptions::new().write(true).create_new(true).open(&at);
    let mut new = made.map_err(|e| match at == path {
        true => e,
        false => {
            let why = format!("it is a link to {}: {e}", super::shown(&at));
            io::Error::new(e.kind(), why)
        }
    })?;
    new.write_all(bytes)
        .and_then(|()| new.sync_all())
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&at);
        })
}

/// Where the link `path` leads, whether or not anything is there; itself when it is none.
fn led_to(path: &Path) -> io::Result<PathBuf> {
    let mut at = path.to_path_buf();
    // As many as a system follows.
    for _ in 0..40 {
        match std::fs::read_link(&at) {
            Ok(to) => at = at.parent().unwrap_or(Path::new("")).join(to),
            Err(_) => return Ok(at),
        }
    }
    Err(io::Error::other("it is a link that leads nowhere"))
}

/// Puts `bytes` in the place of `was`, which was read from `file`: by a new file that takes its name, so whole or not at all.
/// Where a new one cannot be had, or would not be what the old one is (it has a second name or another owner, or carries
/// what cannot be copied), the old one is written over. A link stays one, and nobody can read the new file, not for a
/// moment, who could not read the old one.
///
/// # Errors
/// It cannot be written; or it holds something else than `was` by now, which is of the kind
/// [`io::ErrorKind::ResourceBusy`]. The file is as it was.
pub fn replace(file: &Path, was: &[u8], bytes: &[u8]) -> io::Result<()> {
    let file = std::fs::canonicalize(file)?;
    match by_a_new_one(&file, was, bytes) {
        Ok(true) => Ok(()),
        Ok(false) => in_place(&file, was, bytes),
        // The folder may not be written, or the file is mounted by itself. What [`saved_again`] says is not the system's.
        Err(e) if e.raw_os_error().is_some() && refused(e.kind()) => in_place(&file, was, bytes),
        Err(e) => Err(e),
    }
}

fn refused(kind: io::ErrorKind) -> bool {
    use io::ErrorKind as K;
    matches!(
        kind,
        K::PermissionDenied | K::ResourceBusy | K::ReadOnlyFilesystem | K::CrossesDevices
    )
}

fn saved_again() -> io::Error {
    let why = "it was saved again meanwhile, and stays as it is";
    io::Error::new(io::ErrorKind::ResourceBusy, why)
}

/// [`replace`] by a new file; `false`: it would not be what the old one is, which was left as it was.
fn by_a_new_one(file: &Path, was: &[u8], bytes: &[u8]) -> io::Result<bool> {
    // One that a person may not write is not replaced either, though the folder would allow it.
    let old = OpenOptions::new().read(true).write(true).open(file)?;
    if !has_one_name(&old)? {
        return Ok(false);
    }
    let mut beside = file.file_name().unwrap_or_default().to_owned();
    beside.push(format!(".doze-{}", std::process::id()));
    let beside = file.with_file_name(beside);
    // What a doze that was killed left there.
    let _ = std::fs::remove_file(&beside);
    let written = || {
        let mut new = beside_it(&beside, &old.metadata()?.permissions())?;
        if !same_owner(&old, &new)? || !marks::carried_over(&old, &new) {
            return Ok(false);
        }
        new.write_all(bytes)?;
        new.sync_all()?;
        drop((new, old));
        // Last, so that hardly any time is left in which a save would be lost.
        if std::fs::read(file)? != was {
            return Err(saved_again());
        }
        std::fs::rename(&beside, file).map(|()| true)
    };
    let done = written();
    if !matches!(done, Ok(true)) {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// [`replace`] in the file itself. When it cannot be written to its end, what it had is put back.
fn in_place(file: &Path, was: &[u8], bytes: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(file)?;
    let mut now = Vec::new();
    f.read_to_end(&mut now)?;
    if now != was {
        return Err(saved_again());
    }
    let done = write_over(&mut f, bytes);
    if done.is_err() {
        let _ = write_over(&mut f, was);
    }
    done
}

fn write_over(f: &mut File, bytes: &[u8]) -> io::Result<()> {
    f.seek(SeekFrom::Start(0))?;
    f.write_all(bytes)?;
    f.set_len(bytes.len() as u64)?;
    f.sync_all()
}

/// Whether no other name (a hard link) leads to it: that one would keep the old text.
#[cfg(unix)]
fn has_one_name(f: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    Ok(f.metadata()?.nlink() == 1)
}

#[cfg(unix)]
fn same_owner(old: &File, new: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    let (old, new) = (old.metadata()?, new.metadata()?);
    Ok((old.uid(), old.gid()) == (new.uid(), new.gid()))
}

#[cfg(windows)]
fn has_one_name(_: &File) -> io::Result<bool> {
    Ok(true)
}

#[cfg(windows)]
fn same_owner(_: &File, _: &File) -> io::Result<bool> {
    Ok(true)
}

/// A new file that has `like` before anything is in it.
fn beside_it(path: &Path, like: &std::fs::Permissions) -> io::Result<File> {
    let mut how = OpenOptions::new();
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

    /// `doze init` where doze.hcl is a link into a folder of shared files, before that file is made.
    #[cfg(unix)]
    #[test]
    fn a_link_to_no_file_yet_is_written_through() {
        let t = tempfile::tempdir().unwrap();
        let link = t.path().join("doze.hcl");
        std::os::unix::fs::symlink("deep/shared.hcl", &link).unwrap();
        let e = create_new(&link, b"new").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert!(e.to_string().contains("shared.hcl"), "{e}");
        std::fs::create_dir(t.path().join("deep")).unwrap();
        create_new(&link, b"new").unwrap();
        assert_eq!(
            std::fs::read(t.path().join("deep/shared.hcl")).unwrap(),
            b"new"
        );
        let e = create_new(&link, b"newer").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        std::os::unix::fs::symlink("round", t.path().join("round")).unwrap();
        create_new(&t.path().join("round"), b"").unwrap_err();
    }

    #[cfg(unix)]
    #[test]
    fn a_file_with_two_names_keeps_both() {
        let t = tempfile::tempdir().unwrap();
        let (file, other) = (t.path().join("doze.hcl"), t.path().join("other.hcl"));
        std::fs::write(&file, "the old, longer text").unwrap();
        std::fs::hard_link(&file, &other).unwrap();
        replace(&file, b"the old, longer text", b"new").unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"new");
        let e = replace(&file, b"old", b"newer").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::ResourceBusy);
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
    }

    /// The file may be written, and its folder may not.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_may_not_be_written_is_no_reason() {
        use std::os::unix::fs::PermissionsExt as _;
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        std::fs::write(&file, "old").unwrap();
        let folder =
            |mode| std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(mode));
        folder(0o500).unwrap();
        let (busy, done) = (
            replace(&file, b"read", b"new"),
            replace(&file, b"old", b"new"),
        );
        folder(0o700).unwrap();
        assert_eq!(busy.unwrap_err().kind(), io::ErrorKind::ResourceBusy);
        done.unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
    }

    /// Finder's tags, and who else may read it.
    #[cfg(target_os = "macos")]
    #[test]
    fn what_the_file_carries_stays() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        std::fs::write(&file, "old").unwrap();
        let ran = |program: &str, args: &[&str]| {
            let out = std::process::Command::new(program)
                .args(args)
                .arg(&file)
                .output();
            let out = out.unwrap();
            assert!(out.status.success(), "{program}: {out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        ran("xattr", &["-w", "com.example.tag", "red"]);
        ran("chmod", &["+a", "everyone deny delete"]);
        replace(&file, b"old", b"new").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(ran("xattr", &["-p", "com.example.tag"]).trim(), "red");
        let listed = ran("ls", &["-le"]);
        assert!(listed.contains("everyone deny delete"), "{listed}");
        ran("chmod", &["-N"]);
    }
}
