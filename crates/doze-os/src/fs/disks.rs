//! The disks that are mounted in a folder, and removing a folder whole without going into one: `remove_dir_all` does not
//! look, and empties what is mounted. Told by the system's own list of mounts and not by a device's number, for a folder of
//! the same disk may be mounted there too (`mount --bind`). Windows mounts a disk on a folder as a link, which goes as one.

use std::io;
use std::path::{Path, PathBuf};

/// Each place at `at` or under it where a disk, or a folder of one, is mounted, written as `at` is. When `at` is a
/// link: in the folder it leads to.
///
/// # Errors
/// It cannot be told.
pub fn disks_in(at: &Path) -> io::Result<Vec<PathBuf>> {
    let real = match std::fs::canonicalize(at) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        real => real?,
    };
    let within = |disk: PathBuf| {
        let rel = disk.strip_prefix(&real).ok()?;
        // Joined with nothing it would end in a slash.
        let itself = rel.as_os_str().is_empty();
        Some(if itself { at.to_owned() } else { at.join(rel) })
    };
    Ok(mounted()?.into_iter().filter_map(within).collect())
}

/// Removes `at`, a folder with all in it or a file. A link goes as a link. A folder with a disk in it stays whole.
///
/// # Errors
/// A disk is mounted there, that cannot be told, or something in it could not be removed.
pub fn remove_whole(at: &Path) -> io::Result<()> {
    if !std::fs::symlink_metadata(at)?.is_dir() {
        return std::fs::remove_file(at);
    }
    no_disk_in(at)?;
    std::fs::remove_dir_all(at)
}

/// `Ok` when no disk is mounted at `at` or under it, so all of it may go.
///
/// # Errors
/// Where one is, or why it cannot be told.
pub fn no_disk_in(at: &Path) -> io::Result<()> {
    disks_in(at)?.first().map_or(Ok(()), |disk| {
        let disk = super::shown(disk);
        Err(io::Error::other(format!(
            "a disk is mounted at {disk}, so all of it stays"
        )))
    })
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // getfsstat: each block says why it is sound
fn mounted() -> io::Result<Vec<PathBuf>> {
    use std::os::unix::ffi::OsStrExt as _;
    let count = |n: libc::c_int| {
        usize::try_from(n)
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(io::Error::last_os_error)
    };
    // SAFETY: with no buffer it only counts.
    let there = count(unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) })?;
    let mut all: Vec<libc::statfs> = Vec::with_capacity(there + 16); // some may come meanwhile
    let bytes = all.capacity() * size_of::<libc::statfs>();
    let bytes = libc::c_int::try_from(bytes).map_err(io::Error::other)?;
    // SAFETY: the buffer is `bytes` long and is the vector's own.
    let got = count(unsafe { libc::getfsstat(all.as_mut_ptr(), bytes, libc::MNT_NOWAIT) })?;
    // SAFETY: the system filled that many of them, never more than there is room for.
    unsafe { all.set_len(got.min(all.capacity())) };
    let place = |m: &libc::statfs| {
        let name = m.f_mntonname.map(|c| c.to_ne_bytes()[0]);
        let name = name.split(|b| *b == 0).next().unwrap_or_default();
        let at = Path::new(std::ffi::OsStr::from_bytes(name));
        // The disk with the people's files is also shown at the top.
        at.strip_prefix("/System/Volumes/Data")
            .map_or_else(|_| at.to_owned(), |rel| Path::new("/").join(rel))
    };
    Ok(all.iter().map(place).collect())
}

#[cfg(any(test, not(any(target_os = "macos", windows))))]
#[cfg(unix)]
fn listed(text: &[u8]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    let place = |line: &[u8]| {
        let raw = line.split(|b| *b == b' ').nth(1)?;
        Some(PathBuf::from(std::ffi::OsString::from_vec(plain(raw))))
    };
    text.split(|b| *b == b'\n').filter_map(place).collect()
}

/// A path of the list as it is: the list has a space, a tab, a new line and a backslash as `\` and three digits.
#[cfg(any(test, not(any(target_os = "macos", windows))))]
#[cfg(unix)]
fn plain(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((first, more)) = rest.split_first() {
        let code = more.first_chunk::<3>().filter(|_| *first == b'\\');
        let code = code.and_then(|c| std::str::from_utf8(c).ok());
        if let Some(byte) = code.and_then(|c| u8::from_str_radix(c, 8).ok()) {
            out.push(byte);
            rest = more.get(3..).unwrap_or_default();
        } else {
            out.push(*first);
            rest = more;
        }
    }
    out
}

#[cfg(all(unix, not(target_os = "macos")))]
fn mounted() -> io::Result<Vec<PathBuf>> {
    std::fs::read("/proc/self/mounts").map(|text| listed(&text))
}

#[cfg(windows)]
#[allow(clippy::unnecessary_wraps)] // WHY: the others can fail
fn mounted() -> io::Result<Vec<PathBuf>> {
    Ok(Vec::new())
}

#[cfg(all(test, unix))]
#[path = "disks_tests.rs"]
mod tests;
