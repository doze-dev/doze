//! Unix: mode 0700; clone with `cp` (macOS: `-c` uses clonefile; Linux: `--reflink=auto`).

use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub(super) fn file_id(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.ino())
}

pub(super) fn still_at(file: &std::fs::File, path: &Path) -> bool {
    let is = |m: std::fs::Metadata| (m.dev(), m.ino());
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(open), Ok(there)) => is(open) == is(there),
        _ => false,
    }
}

pub(super) fn mode(path: &Path) -> Option<u32> {
    std::fs::symlink_metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777)
}

pub(super) fn drop_shared_write(path: &Path) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    let mode = meta.permissions().mode();
    if mode & 0o022 != 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7755))?;
    }
    if meta.is_dir() {
        for e in std::fs::read_dir(path)? {
            drop_shared_write(&e?.path())?;
        }
    }
    Ok(())
}

pub(super) fn create_private(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

pub(super) fn make_private(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

pub(super) fn make_executable(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

pub(super) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // A new file is created 0600; an existing one keeps its mode on open, so narrow it before writing.
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(bytes)
}

#[cfg(target_os = "macos")]
pub(super) fn clone_dir(src: &Path, dst: &Path) -> io::Result<()> {
    // clonefile shares blocks on APFS; on a volume without it, fall back to a plain recursive copy.
    super::run_cp(&[
        OsStr::new("-c"),
        OsStr::new("-R"),
        src.as_os_str(),
        dst.as_os_str(),
    ])
    .or_else(|_| {
        // A clone that failed partway leaves `dst`; a copy into it would nest `src` inside, so it starts clean.
        let _ = std::fs::remove_dir_all(dst);
        super::run_cp(&[OsStr::new("-R"), src.as_os_str(), dst.as_os_str()])
    })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn clone_dir(src: &Path, dst: &Path) -> io::Result<()> {
    super::run_cp(&[
        OsStr::new("-a"),
        OsStr::new("--reflink=auto"),
        src.as_os_str(),
        dst.as_os_str(),
    ])
}
