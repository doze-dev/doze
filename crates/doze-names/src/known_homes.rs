//! Which doze homes on this machine have a certificate authority of their own, or use its container engine.
//!
//! `<the person's ~/.doze>/homes` lists the other doze homes (`DOZE_HOME`) that made or loaded one, so the roots they
//! use are never taken for a leftover of a home that is gone ([`crate::trust_store::orphaned_roots`], by way of the doctor),
//! and those that made a container ready, so `doze uninstall` leaves the engine that a Linux machine has one of. It is
//! kept outside `ca/`, so removing an authority never forgets the other homes.
//!
//! A home that is gone is taken out again, for its line says nothing. One dropped wrongly would, once it is back and until
//! doze next runs from it (which records it), have its root offered for removal as a leftover: so a home is dropped only
//! when it was deleted, as far as can be told (`gone`), and kept when it may be on a disk that is not connected. A
//! home in the system's temporary folder is a test's or a trial's, and is not written into the person's file at all.

use crate::unread::Unread;
use std::ffi::OsString;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

const HOMES: &str = "homes";

/// The other homes recorded under the person's own home, each once; none when no file is there.
///
/// # Errors
/// It is there, and cannot be read: which homes there are is not known, and no root is a leftover for that.
pub fn known(person: &Path) -> Result<Vec<PathBuf>, Unread> {
    Ok(read(person)?.iter().map(|l| home_of(l)).collect())
}

/// The file's lines, each once, as they are: a folder's name need not be UTF-8.
fn read(person: &Path) -> Result<Vec<Vec<u8>>, Unread> {
    let file = crate::unread::read("the list of doze homes", &person.join(HOMES))?;
    let all = file.unwrap_or_default();
    let mut out: Vec<Vec<u8>> = Vec::new();
    for l in all.split(|b| *b == b'\n').map(<[u8]>::trim_ascii) {
        if !l.is_empty() && !out.iter().any(|o| o == l) {
            out.push(l.to_vec());
        }
    }
    Ok(out)
}

fn home_of(line: &[u8]) -> PathBuf {
    #[cfg(unix)]
    let text: OsString = std::os::unix::ffi::OsStringExt::from_vec(line.to_vec());
    #[cfg(not(unix))]
    let text = OsString::from(String::from_utf8_lossy(line).into_owned());
    text.into()
}

/// [`home_of`], back.
fn line_of(home: &Path) -> Vec<u8> {
    #[cfg(unix)]
    let line = std::os::unix::ffi::OsStrExt::as_bytes(home.as_os_str()).to_vec();
    #[cfg(not(unix))]
    let line = home.display().to_string().into_bytes();
    line
}

/// Records `home` (one whose authority was just made or loaded, or that uses the engine) under the person's own home,
/// when it is another one, and takes out those that are gone.
pub fn remember(home: &Path) {
    if let Some(person) = person_home() {
        remember_in(&person, home);
    }
}

/// `remember`, with the person's home given. Under a test only into a temporary folder: a test's person is the real
/// one, whose home no test may write.
pub fn remember_in(person: &Path, home: &Path) {
    if doze_os::guard::under_test() && !in_temp(person) {
        return;
    }
    let records = records(person, home);
    let new = |known: &[PathBuf]| records && !known.iter().any(|h| h == home);
    // One that cannot be read is only added to: written anew, it would lose the homes it has.
    let before = known(person).unwrap_or_default();
    if !new(&before) && !before.iter().any(|h| gone(h)) {
        return;
    }
    doze_os::guard::real_home_write(person, "record a doze home");
    let _ = doze_os::fs::create_private(person);
    // As root the file is only added to: written anew it would be root's, and the person could not add to it.
    let root = matches!(doze_os::privilege::ids(), Some((0, _)));
    let lock = match root {
        true => None,
        false => doze_os::fs::lock(&person.join("homes.lock")).ok(),
    };
    // Read again under the lock: another program may have written it meanwhile.
    let lines = read(person);
    let all: Vec<PathBuf> = lines.iter().flatten().map(|l| home_of(l)).collect();
    let add = new(&all).then(|| line_of(home));
    let (Ok(lines), Some(_)) = (lines, lock) else {
        if let Some(line) = add {
            append(person, &line);
        }
        return;
    };
    let stay = lines.into_iter().filter(|l| !gone(&home_of(l)));
    let text: Vec<u8> = stay
        .chain(add)
        .flat_map(|l| l.into_iter().chain(*b"\n"))
        .collect();
    let _ = crate::write_atomic::write_atomic(&person.join(HOMES), &text, false);
}

/// Whether `home` is one for `person`'s file: another than their own, and no passing one, unless the person is a test's,
/// in the temporary folder as every home it has.
fn records(person: &Path, home: &Path) -> bool {
    home != person && (!in_temp(home) || in_temp(person))
}

fn append(person: &Path, line: &[u8]) {
    let mut file = std::fs::OpenOptions::new();
    if let Ok(mut f) = file.create(true).append(true).open(person.join(HOMES)) {
        let _ = f.write_all(&[line, b"\n"].concat());
    }
}

/// Whether `home` was deleted, as far as can be told. What is there no more because its disk is not connected looks the
/// same but for where the path ends: at the folder disks appear in, at an empty folder one is mounted on, at a link that
/// leads nowhere, or, for a drive's letter or a share, nowhere at all. Those are kept, and so is what cannot be looked at.
#[must_use]
pub fn gone(home: &Path) -> bool {
    let missing =
        |p: &Path| std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == ErrorKind::NotFound);
    if !home.is_absolute() || !missing(home) {
        return false;
    }
    let Some(left) = home.ancestors().skip(1).find(|p| !missing(p)) else {
        return false;
    };
    let disks = [
        "/",
        "/Volumes",
        "/Network",
        "/mnt",
        "/media",
        "/run/media",
        "/net",
    ];
    let where_disks_are = |p: &Path| {
        disks.iter().any(|d| p == Path::new(d))
            || p.parent()
                .is_some_and(|up| up == Path::new("/media") || up == Path::new("/run/media"))
    };
    if where_disks_are(left) || left.parent().is_none() {
        return false;
    }
    std::fs::read_dir(left).is_ok_and(|mut inside| inside.next().is_some())
}

/// Whether `p` is in the system's temporary folder: this process's, or on Unix the one everybody has.
fn in_temp(p: &Path) -> bool {
    let real = |q: &Path| std::fs::canonicalize(q).unwrap_or_else(|_| q.to_path_buf());
    let place = real(p.parent().unwrap_or(p));
    let within = |tmp: &Path| p.starts_with(tmp) || place.starts_with(real(tmp));
    within(&std::env::temp_dir()) || cfg!(unix) && within(Path::new("/tmp"))
}

/// The person's own doze home, `~/.doze`, whatever `DOZE_HOME` and `HOME` say: from the user database for the person
/// running this (under sudo, `SUDO_UID`'s), so a run as root with `HOME=/var/root` still finds it. Where there are
/// no numeric users (Windows), the profile folder.
pub fn person_home() -> Option<PathBuf> {
    let uid = match doze_os::privilege::ids() {
        Some((0, _)) => std::env::var("SUDO_UID").ok()?.parse().ok()?,
        Some((uid, _)) => uid,
        None => return std::env::home_dir().map(|h| h.join(".doze")),
    };
    doze_os::privilege::home_of(uid).map(|h| h.join(".doze"))
}

#[cfg(test)]
#[path = "known_homes_tests.rs"]
mod tests;
