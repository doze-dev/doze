//! What was written is on the disk itself, and not on its way there: seen to before anything that it replaces goes.
//!
//! On a Mac `fsync` gives a file to the disk, which may keep it in a memory of its own; only `F_FULLFSYNC` (what
//! [`File::sync_all`] does there) empties that, for all that was given to it before, and takes some milliseconds
//! each time. So each file is given to the disk, and that memory is emptied once at the end.

use std::fs::{self, File};
use std::io;
use std::path::Path;

/// All that is in the folder `top`, and itself.
pub(crate) fn tree(top: &Path) -> io::Result<()> {
    let mut left = vec![top.to_owned()];
    let mut all = true;
    while let Some(at) = left.pop() {
        let kind = fs::symlink_metadata(&at)?.file_type();
        if kind.is_dir() {
            for e in fs::read_dir(&at)? {
                left.push(e?.path());
            }
        }
        if kind.is_dir() || kind.is_file() {
            all &= given(&at, kind.is_dir())?;
        }
    }
    if !all {
        everything();
    }
    folder(top)
}

/// The names in the folder `at`: one that was made or renamed there is there after a power cut.
pub(crate) fn folder(at: &Path) -> io::Result<()> {
    // Windows cannot open a folder to flush it; its file system journals what is in one.
    match cfg!(unix) {
        true => File::open(at)?.sync_all(),
        false => Ok(()),
    }
}

/// `false`: it lets nobody open it.
#[cfg(unix)]
fn given(at: &Path, _: bool) -> io::Result<bool> {
    match File::open(at) {
        Ok(f) => Ok(rustix::fs::fsync(&f).map(|()| true)?),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(not(unix))]
fn given(at: &Path, folder: bool) -> io::Result<bool> {
    if folder {
        return Ok(true);
    }
    match File::options().write(true).open(at) {
        Ok(f) => f.sync_all().map(|()| true),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(false),
        Err(e) => Err(e),
    }
}

fn everything() {
    #[cfg(unix)]
    rustix::fs::sync();
}
