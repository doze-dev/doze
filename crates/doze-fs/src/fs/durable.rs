//! Whole-file helpers that do not tear.

use std::io;
use std::path::{Path, PathBuf};

use super::{Fs, FsFile};

/// The bytes of a file, or `None` if there is no such file.
///
/// # Errors
/// Any failure other than a missing file.
pub fn read_file<F: Fs>(fs: &F, path: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match fs.open_existing(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = usize::try_from(file.size()?).map_err(|_| io::Error::other("file too large"))?;
    let mut out = vec![0; len];
    let mut filled = 0;
    while filled < len {
        let got = file.read_at(out.get_mut(filled..).unwrap_or_default(), filled as u64)?;
        if got == 0 {
            break;
        }
        filled += got;
    }
    out.truncate(filled);
    Ok(Some(out))
}

/// Replaces `path` with `data` so that a crash at any point leaves the old contents or the new, never a torn
/// or empty file: the bytes go to a temporary file that is flushed, the temporary file is renamed over
/// `path`, and the directory is flushed so the rename is on disk too.
///
/// # Errors
/// Any failure; the temporary file is removed.
pub fn write_durably<F: Fs>(fs: &F, path: &Path, data: &[u8]) -> io::Result<()> {
    replace(fs, path, data, F::open_or_create)
}

/// [`write_durably`] for a file that holds a secret: nobody but its owner may read it (mode 0600 on Unix), from before
/// anything is written to it.
///
/// # Errors
/// Any failure; the temporary file is removed.
pub fn write_durably_private<F: Fs>(fs: &F, path: &Path, data: &[u8]) -> io::Result<()> {
    // One left by a write that was cut off may have been made some other way.
    fs.remove_file(&temporary_name(path))?;
    replace(fs, path, data, F::open_or_create_private)
}

fn replace<F: Fs>(
    fs: &F,
    path: &Path,
    data: &[u8],
    open: impl FnOnce(&F, &Path) -> io::Result<(F::File, bool)>,
) -> io::Result<()> {
    let tmp = temporary_name(path);
    let written = open(fs, &tmp)
        .and_then(|(file, _)| write_and_sync(&file, data))
        .and_then(|()| fs.rename(&tmp, path));
    if let Err(e) = written {
        let _ = fs.remove_file(&tmp);
        return Err(e);
    }
    match path.parent() {
        Some(dir) => fs.sync_dir(dir),
        None => Ok(()),
    }
}

/// Where [`write_durably`] stages `path`.
#[must_use]
pub(super) fn temporary_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

fn write_and_sync(file: &impl FsFile, data: &[u8]) -> io::Result<()> {
    file.set_len(0)?;
    file.write_all_at(data, 0)?;
    file.sync_data()
}

/// Makes `path` and any missing parents, and flushes the parent of each directory it made, so that all of them are
/// there after a power cut.
///
/// # Errors
/// Anything the system refuses.
pub fn create_dirs_durably<F: Fs>(fs: &F, path: &Path) -> io::Result<()> {
    let mut so_far = PathBuf::new();
    for part in path.components() {
        let parent = so_far.clone();
        so_far.push(part);
        // A drive (`C:`) or the root is there already, and never made (Windows refuses even to try).
        if matches!(
            part,
            std::path::Component::Prefix(_) | std::path::Component::RootDir
        ) {
            continue;
        }
        if fs.create_dir(&so_far)? && !parent.as_os_str().is_empty() {
            fs.sync_dir(&parent)?;
        }
    }
    Ok(())
}
