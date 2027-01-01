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
    clear_leftovers(&file);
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

/// Whether the old file is written over when no new one could be made beside it. On Windows that one is asked for with the
/// right to change its list, which a folder on the network may refuse with any error. A full disk is none of that.
fn without_a_new_one(e: &io::Error, windows: bool) -> bool {
    use io::ErrorKind as K;
    refused(e.kind()) || (windows && !matches!(e.kind(), K::StorageFull | K::QuotaExceeded))
}

fn saved_again() -> io::Error {
    let why = "it was saved again meanwhile, and stays as it is";
    io::Error::new(io::ErrorKind::ResourceBusy, why)
}

/// [`replace`] by a new file; `false`: it would not be what the old one is, which was left as it was.
fn by_a_new_one(file: &Path, was: &[u8], bytes: &[u8]) -> io::Result<bool> {
    // One that a person may not write is not replaced either, though the folder would allow it.
    let old = OpenOptions::new().read(true).write(true).open(file)?;
    // What the system cannot tell, here and of the owner, is taken as a no: then the old file stays the one it is.
    if !has_one_name(&old).unwrap_or(false) {
        return Ok(false);
    }
    let mut beside = file.file_name().unwrap_or_default().to_owned();
    beside.push(format!("{BESIDE}{}", std::process::id()));
    let beside = file.with_file_name(beside);
    let written = || {
        let mut new = match beside_it(&beside, &old.metadata()?.permissions()) {
            Ok(new) => new,
            Err(e) if without_a_new_one(&e, cfg!(windows)) => return Ok(false),
            Err(e) => return Err(e),
        };
        if !same_owner(&old, &new).unwrap_or(false) || !marks::carried_over(&old, &new) {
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
        take_away(&beside);
    }
    done
}

/// What stands between the name of a file and the number of the process that writes the new one beside it.
const BESIDE: &str = ".doze-";

/// Removes what a doze that was killed left beside `file`: the regular files of exactly that name whose process is gone.
fn clear_leftovers(file: &Path) {
    let folder = file.parent().and_then(|dir| std::fs::read_dir(dir).ok());
    let Some(name) = file.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    for e in folder.into_iter().flatten().flatten() {
        let beside = e.file_name();
        let pid = beside.to_str().and_then(|b| writer(name, b));
        let gone = pid.is_some_and(|p| p == std::process::id() || !crate::process::alive(p));
        // Of the entry itself: a link is none of doze's.
        if gone && e.file_type().is_ok_and(|kind| kind.is_file()) {
            take_away(&e.path());
        }
    }
}

/// The process that `beside` is named after, as [`by_a_new_one`] names the new file of `name`.
fn writer(name: &str, beside: &str) -> Option<u32> {
    let number = beside.strip_prefix(name)?.strip_prefix(BESIDE)?;
    let pid: u32 = number.parse().ok()?;
    (pid.to_string() == number).then_some(pid)
}

/// Removes a new file, whatever access list it was given by then: the old one's may say that nobody deletes it.
fn take_away(beside: &Path) {
    if std::fs::remove_file(beside).is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied) {
        marks::without_list(beside);
        let _ = std::fs::remove_file(beside);
    }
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

/// First over all that is there, and then cut to its length. So a doze that is killed between the two leaves the new text and
/// empty lines, which the next `doze fmt` takes away, and no end of the old text, which would be read as blocks.
fn write_over(f: &mut File, bytes: &[u8]) -> io::Result<()> {
    cover(f, bytes)?;
    f.set_len(bytes.len() as u64)?;
    f.sync_all()
}

/// Writes `bytes` at once, with a line end in the place of whatever is there after them.
fn cover(f: &mut File, bytes: &[u8]) -> io::Result<()> {
    let there = usize::try_from(f.metadata()?.len()).unwrap_or(bytes.len());
    let mut all = bytes.to_vec();
    all.resize(there.max(bytes.len()), b'\n');
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&all)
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
fn has_one_name(f: &File) -> io::Result<bool> {
    Ok(super::windows::names_of(f)? == 1)
}

/// The owner may always change who else may read it.
#[cfg(windows)]
fn same_owner(old: &File, new: &File) -> io::Result<bool> {
    use super::access_list::Access;
    Ok(Access::of(old)?.same_owner(&Access::of(new)?))
}

/// A new file that has `like` before anything is in it. On Windows it is born with the folder's access list, so nobody else
/// can open it to read or write before it is closed: by then it has the old one's. That does not keep out who asks only for
/// the right to change the list or the owner: whoever the folder's list gives that right could open it so in the moment
/// before it has the old one's, and let themselves in later.
fn beside_it(path: &Path, like: &std::fs::Permissions) -> io::Result<File> {
    let mut how = OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        how.mode(like.mode() & 0o777);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_GENERIC_WRITE, READ_CONTROL, WRITE_DAC,
        };
        how.access_mode(FILE_GENERIC_WRITE | READ_CONTROL | WRITE_DAC)
            .share_mode(0);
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
    fn a_folder_that_cannot_have_a_new_file_is_no_reason_and_a_full_disk_is() {
        use io::ErrorKind as K;
        let goes_on = |kind: K, windows| without_a_new_one(&io::Error::from(kind), windows);
        for kind in [K::PermissionDenied, K::ReadOnlyFilesystem] {
            assert!(goes_on(kind, false) && goes_on(kind, true), "{kind}");
        }
        // ERROR_NOT_SUPPORTED, ERROR_INVALID_PARAMETER, and ERROR_INVALID_FUNCTION, which has no kind of its own.
        for kind in [K::Unsupported, K::InvalidInput, K::Other] {
            assert!(goes_on(kind, true) && !goes_on(kind, false), "{kind}");
        }
        for kind in [K::StorageFull, K::QuotaExceeded] {
            assert!(!goes_on(kind, true) && !goes_on(kind, false), "{kind}");
        }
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

    /// Those of a doze that was killed, and nothing else that is there.
    #[cfg(unix)]
    #[test]
    fn what_a_killed_doze_left_is_cleared() {
        let t = tempfile::tempdir().unwrap();
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        let dead = ended.id();
        ended.wait().unwrap();
        let file = t.path().join("doze.hcl");
        std::fs::write(&file, "old").unwrap();
        let init = "doze.hcl.doze-1".to_owned();
        let kept = [
            init,
            format!("doze.hcl.doze-{dead}x"),
            format!("doze.hcl.doze-0{dead}"),
            format!("doze.hcl.doze-+{dead}"),
            format!("other.hcl.doze-{dead}"),
            format!("a.doze.hcl.doze-{dead}"),
            "doze.hcl.doze-".to_owned(),
        ];
        for name in &kept {
            std::fs::write(t.path().join(name), "a person's").unwrap();
        }
        let left = t.path().join(format!("doze.hcl.doze-{dead}"));
        std::fs::write(&left, "half").unwrap();
        replace(&file, b"old", b"new").unwrap();
        assert!(!left.exists());
        std::os::unix::fs::symlink("doze.hcl", &left).unwrap();
        replace(&file, b"new", b"newer").unwrap();
        assert!(left.exists(), "a link is none of doze's");
        std::fs::remove_file(&left).unwrap();
        std::fs::create_dir(&left).unwrap();
        replace(&file, b"newer", b"new").unwrap();
        assert!(left.is_dir());
        let there = names(t.path());
        assert!(kept.iter().all(|k| there.contains(k)), "{there:?}");
        assert_eq!(there.len(), kept.len() + 2);
    }

    /// As a kill between the two steps of a write in place leaves it.
    #[test]
    fn a_write_in_place_leaves_no_end_of_the_old_text() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        let old = b"app \"a\" {}\napp \"b\" {}\n";
        for new in [
            &b"app \"c\" {}\n"[..],
            b"",
            b"app \"a\" {}\napp \"b\" {}\n# longer\n",
        ] {
            std::fs::write(&file, old).unwrap();
            let mut f = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&file)
                .unwrap();
            cover(&mut f, new).unwrap();
            let half = std::fs::read(&file).unwrap();
            assert!(half.starts_with(new));
            assert!(half.iter().skip(new.len()).all(|b| *b == b'\n'), "{half:?}");
            write_over(&mut f, new).unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), new);
        }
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
        assert_eq!(names(t.path()), ["doze.hcl"], "nothing is left beside it");
        ran("chmod", &["-N"]);
    }

    /// The folder gives every new file in it a list that lets everybody read, and the person took it from this one.
    #[cfg(target_os = "macos")]
    #[test]
    fn what_the_folder_hands_down_does_not_open_a_closed_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let t = tempfile::tempdir().unwrap();
        let ran = |program: &str, args: &[&str], of: &Path| {
            let mut run = std::process::Command::new(program);
            let out = run.args(args).arg(of).output().unwrap();
            assert!(out.status.success(), "{program}: {out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        let handed = "everyone allow read,file_inherit";
        ran("chmod", &["+a", handed], t.path());
        let (file, other) = (t.path().join("doze.hcl"), t.path().join("other"));
        std::fs::write(&other, "").unwrap();
        assert!(ran("ls", &["-le"], &other).contains("everyone"));
        std::fs::write(&file, "old").unwrap();
        ran("chmod", &["-N"], &file);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let like = std::fs::metadata(&file).unwrap().permissions();
        let old = File::open(&file).unwrap();
        let beside = t.path().join("new");
        // Not even while it is empty: who opens it then reads what is written later.
        assert!(!marks::carried_over(
            &old,
            &beside_it(&beside, &like).unwrap()
        ));
        replace(&file, b"old", b"new").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        let listed = ran("ls", &["-le"], &file);
        assert!(!listed.contains("everyone"), "{listed}");
    }

    /// The same on Linux, where a folder has a "default" list for that.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_the_folder_hands_down_does_not_open_a_closed_file() {
        use rustix::fs::{XattrFlags, lgetxattr, lremovexattr, lsetxattr};
        let t = tempfile::tempdir().unwrap();
        // Version 2, and then tag, rights and id of each: the owner, user 12345, the group, the mask, others.
        let none = u32::MAX;
        let mut list = 2u32.to_le_bytes().to_vec();
        for (tag, may, id) in [
            (0x01u16, 6u16, none),
            (0x02, 4, 12345),
            (0x04, 4, none),
            (0x10, 4, none),
            (0x20, 0, none),
        ] {
            list.extend(tag.to_le_bytes());
            list.extend(may.to_le_bytes());
            list.extend(id.to_le_bytes());
        }
        let handed = "system.posix_acl_default";
        match lsetxattr(t.path(), handed, &list, XattrFlags::empty()) {
            // A disk without lists hands none down.
            Err(rustix::io::Errno::OPNOTSUPP) => return,
            done => done.unwrap(),
        }
        let file = t.path().join("doze.hcl");
        std::fs::write(&file, "old").unwrap();
        let has = |file: &Path| {
            let mut room = [0u8; 256];
            lgetxattr(file, "system.posix_acl_access", room.as_mut_slice()).is_ok()
        };
        assert!(has(&file), "it was handed down");
        lremovexattr(&file, "system.posix_acl_access").unwrap();
        replace(&file, b"old", b"new").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert!(!has(&file));
    }
}
