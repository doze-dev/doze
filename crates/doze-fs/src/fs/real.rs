//! The real file system: `std::fs` with positioned reads and writes.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
#[cfg(target_vendor = "apple")]
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::UNIX_EPOCH;

use super::{DirEntry, Fs, FsFile};

/// How far a flush goes on macOS. Each keeps what was flushed through a crash of the program; they differ in what a power cut
/// can do. Elsewhere there is one: Linux's `fsync` is already the whole flush.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flush {
    /// The drive empties its write cache (`F_FULLFSYNC`, what std's `sync_data` and `sync_all` do there): what was flushed is
    /// kept. Milliseconds, and it empties the cache for every program on the machine. The default.
    Full,
    /// The drive writes down all it was given ahead of anything that comes later (`F_BARRIERFSYNC`), and nobody waits for
    /// that: a power cut takes the last writes, whole and in order, so a database or a file that replaced another is never
    /// left half written. A tenth of the time of `Full`.
    Ordered,
    /// The drive has the data (`fsync(2)`), and may write it down in any order: only for a log whose reader checks its end.
    Handed,
}

#[cfg(target_vendor = "apple")]
static FLUSH: AtomicU8 = AtomicU8::new(Flush::Full as u8);

/// How every flush of this process ends from now on (macOS; elsewhere this does nothing).
pub fn flush_as(how: Flush) {
    #[cfg(target_vendor = "apple")]
    FLUSH.store(how as u8, Ordering::Relaxed);
    #[cfg(not(target_vendor = "apple"))]
    let _ = how;
}

/// `true` is [`Flush::Full`], `false` is [`Flush::Handed`].
pub fn full_flush(on: bool) {
    flush_as(if on { Flush::Full } else { Flush::Handed });
}

/// Flushes `file`'s data, on macOS as [`flush_as`] says.
fn flush(file: &File) -> io::Result<()> {
    #[cfg(target_vendor = "apple")]
    if let Some(done) = short_of_full(file) {
        return done;
    }
    file.sync_data()
}

/// Flushes a directory's entries, on macOS as [`flush_as`] says.
#[cfg(unix)]
fn flush_dir(dir: &File) -> io::Result<()> {
    #[cfg(target_vendor = "apple")]
    if let Some(done) = short_of_full(dir) {
        return done;
    }
    dir.sync_all()
}

/// The flush asked for, if it is less than the full one; `None` when the full one is due, also because this file system
/// has no barriers (a network share, a stick).
#[cfg(target_vendor = "apple")]
fn short_of_full(file: &File) -> Option<io::Result<()>> {
    use nix::errno::Errno;
    use nix::fcntl::{FcntlArg, fcntl};
    let how = FLUSH.load(Ordering::Relaxed);
    if how == Flush::Handed as u8 {
        return Some(nix::unistd::fsync(file).map_err(io::Error::from));
    }
    if how == Flush::Full as u8 {
        return None;
    }
    match fcntl(file, FcntlArg::F_BARRIERFSYNC) {
        Ok(_) => Some(Ok(())),
        Err(Errno::ENOTSUP | Errno::EINVAL | Errno::ENOTTY) => None,
        Err(e) => Some(Err(e.into())),
    }
}

/// The operating system's files.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealFs;

impl Fs for RealFs {
    type File = RealFile;

    fn open_existing(&self, path: &Path) -> io::Result<RealFile> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(RealFile(file))
    }

    fn open_or_create(&self, path: &Path) -> io::Result<(RealFile, bool)> {
        self.create(path, false)
    }

    fn open_or_create_private(&self, path: &Path) -> io::Result<(RealFile, bool)> {
        self.create(path, true)
    }

    #[cfg(unix)]
    fn restrict_to_owner(&self, path: &Path) -> io::Result<bool> {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)?.permissions().mode();
        if mode & 0o077 == 0 {
            return Ok(false);
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(true)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<bool> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn create_dir(&self, path: &Path) -> io::Result<bool> {
        match std::fs::create_dir(path) {
            Ok(()) => Ok(true),
            // Made by someone else in the meantime is fine; a file in its place is not. Windows answers "access denied",
            // not "it is there", to making a drive's root (`C:\`), so any refusal of a directory that is there is the same.
            Err(e)
                if (e.kind() == io::ErrorKind::AlreadyExists || cfg!(windows)) && path.is_dir() =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    fn remove_dir(&self, path: &Path) -> io::Result<bool> {
        match std::fs::remove_dir(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            // A name that is not UTF-8 is not one of ours.
            if let Ok(name) = entry.file_name().into_string() {
                out.push(DirEntry {
                    name,
                    is_dir: entry.file_type()?.is_dir(),
                });
            }
        }
        Ok(out)
    }

    #[cfg(unix)]
    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        flush_dir(&File::open(path)?)
    }

    /// `FlushFileBuffers` on the directory itself: a directory opens on Windows only with `FILE_FLAG_BACKUP_SEMANTICS`, and
    /// flushes only when opened for writing. Without it, a removal or rename the callers made durable (the clean-stop
    /// marker's removal at start above all) could come back after a power cut, as NTFS writes its log lazily.
    #[cfg(windows)]
    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        /// winbase.h: open a directory, not only a file.
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?
            .sync_all()
    }

    #[cfg(not(any(unix, windows)))]
    fn sync_dir(&self, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    /// The file's metadata, without opening it (a symbolic link is looked at, not followed).
    fn stat(&self, path: &Path) -> io::Result<super::FileStat> {
        let meta = std::fs::symlink_metadata(path)?;
        let since = meta.modified()?.duration_since(UNIX_EPOCH);
        Ok(super::FileStat {
            bytes: meta.len(),
            modified_ms: since.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
        })
    }

    /// `statvfs`: the volume's blocks times its fragment size, and the blocks free to an unprivileged process. (Feature `space`.)
    #[cfg(all(unix, feature = "space"))]
    fn space(&self, path: &Path) -> io::Result<Option<super::Space>> {
        let v = rustix::fs::statvfs(path)?;
        let unit = v.f_frsize;
        Ok(Some(super::Space {
            total: v.f_blocks.saturating_mul(unit),
            free: v.f_bavail.saturating_mul(unit),
        }))
    }

    /// `GetDiskFreeSpaceExW` (in doze-fs-space): the volume's bytes, and those this process may still write. (Feature `space`.)
    #[cfg(all(windows, feature = "space"))]
    fn space(&self, path: &Path) -> io::Result<Option<super::Space>> {
        let r = doze_fs_space::room(path)?;
        Ok(Some(super::Space {
            total: r.total,
            free: r.free,
        }))
    }
}

impl RealFs {
    /// `open_or_create`, with the file made for its owner alone if `private` (on Unix).
    fn create(&self, path: &Path, private: bool) -> io::Result<(RealFile, bool)> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        // `create_new` is atomic: whichever call gets AlreadyExists knows it did not make the file.
        match options.open(path) {
            Ok(file) => Ok((RealFile(file), true)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                Ok((self.open_existing(path)?, false))
            }
            Err(e) => Err(e),
        }
    }
}

/// An open file of the operating system.
#[derive(Debug)]
pub struct RealFile(File);

impl FsFile for RealFile {
    #[cfg(unix)]
    fn read_at(&self, buf: &mut [u8], pos: u64) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(&self.0, buf, pos)
    }

    #[cfg(windows)]
    fn read_at(&self, buf: &mut [u8], pos: u64) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(&self.0, buf, pos)
    }

    #[cfg(unix)]
    fn write_all_at(&self, data: &[u8], pos: u64) -> io::Result<()> {
        std::os::unix::fs::FileExt::write_all_at(&self.0, data, pos)
    }

    /// One `pwritev` for all of `parts` (more only if the system writes less than asked). Where rustix is not built in (the
    /// lean broker on Linux), each part is written in turn.
    #[cfg(any(target_vendor = "apple", all(unix, feature = "space")))]
    fn write_all_vectored_at(&self, parts: &[&[u8]], pos: u64) -> io::Result<()> {
        // The slices are kept on the stack: a batch is two parts (a header and a body), and a write per batch should not
        // allocate. More parts than that fall back to a Vec.
        const ON_STACK: usize = 4;
        let total: usize = parts.iter().map(|p| p.len()).sum();
        let mut done = 0;
        while done < total {
            // The parts from `done` on: the first cut where an earlier write stopped inside it.
            let mut skip = done;
            let rest = parts.iter().filter_map(|p| {
                if skip >= p.len() {
                    skip -= p.len();
                    return None;
                }
                let rest = p.get(skip..).unwrap_or_default();
                skip = 0;
                Some(std::io::IoSlice::new(rest))
            });
            let mut stack = [std::io::IoSlice::new(&[]); ON_STACK];
            let heap: Vec<std::io::IoSlice<'_>>;
            let left: &[std::io::IoSlice<'_>] = if parts.len() <= ON_STACK {
                let mut n = 0;
                for (slot, slice) in stack.iter_mut().zip(rest) {
                    *slot = slice;
                    n += 1;
                }
                stack.get(..n).unwrap_or_default()
            } else {
                heap = rest.collect();
                &heap
            };
            let n = rustix::io::pwritev(&self.0, left, pos + done as u64)?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            done += n;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn write_all_at(&self, data: &[u8], pos: u64) -> io::Result<()> {
        let (mut data, mut pos) = (data, pos);
        while !data.is_empty() {
            let n = std::os::windows::fs::FileExt::seek_write(&self.0, data, pos)?;
            data = data.get(n..).unwrap_or_default();
            pos += n as u64;
        }
        Ok(())
    }

    fn set_len(&self, len: u64) -> io::Result<()> {
        self.0.set_len(len)
    }

    fn size(&self) -> io::Result<u64> {
        Ok(self.0.metadata()?.len())
    }

    fn sync_data(&self) -> io::Result<()> {
        flush(&self.0)
    }

    fn modified_ms(&self) -> io::Result<i64> {
        let since = self.0.metadata()?.modified()?.duration_since(UNIX_EPOCH);
        Ok(since.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)))
    }
}
