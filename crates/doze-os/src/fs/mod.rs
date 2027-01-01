//! Files and directories: exclusive locks between processes, directories only the user can open, waiting for a folder
//! to change ([`Watch`]), and cloning a data directory (copy-on-write where the filesystem can) for engine templates.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod access_list;
mod disks;
mod folder;
mod marks;
mod persons;
mod shown;
mod watch;
mod watch_many;
mod whose;
pub use disks::{disks_in, no_disk_in, remove_whole};
pub use folder::{Opened, keep_to_windows, moves_open, rename_folder};
pub use persons::{create_new, replace};
pub use shown::{plain, shown, shown_text};
pub use watch::Watch;
pub use whose::{Sorted, Whose, remove, sort};

/// What macOS's Finder leaves in every folder it shows: nobody's file.
pub const FINDER: &str = ".DS_Store";
pub use watch_many::Watches;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

/// An exclusive lock on a file, held until dropped (or the process exits, however it exits).
///
/// It is let go of in so many words, and not only closed: a program that another thread starts at that moment has a copy of
/// every open file until it runs, and the lock would last as long as that copy.
#[derive(Debug)]
pub struct Lock(File, #[allow(dead_code)] Opened);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Lock {
    /// Writes `text` into the file, for who looks while it is held ([`held`]). On Windows nobody can read it then.
    ///
    /// # Errors
    /// It cannot be written.
    pub fn say(&self, text: &str) -> io::Result<()> {
        use std::io::{Seek as _, SeekFrom, Write as _};
        let mut f = &self.0;
        f.set_len(0)?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(text.as_bytes())
    }
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

/// How long [`lock`] waits: whoever has one of these reads and writes a small file under it.
pub const LOCK_WITHIN: Duration = Duration::from_secs(10);

/// Takes the lock at `path` (creating the file), waiting while another process holds it, but not for ever: one that was
/// suspended, or hangs, has it as long as it is there.
///
/// # Errors
/// It cannot be opened or locked, or is still held after [`LOCK_WITHIN`] ([`io::ErrorKind::TimedOut`]).
pub fn lock(path: &Path) -> io::Result<Lock> {
    lock_within(path, LOCK_WITHIN)
}

/// [`lock`], waiting for `most`.
///
/// # Errors
/// As [`lock`]'s.
pub fn lock_within(path: &Path, most: Duration) -> io::Result<Lock> {
    let from = Instant::now();
    loop {
        if let Some(held) = try_lock(path)? {
            return Ok(held);
        }
        if from.elapsed() >= most {
            let why = format!(
                "another program has had {} locked for {}s; lsof {} shows which",
                shown(path),
                most.as_secs(),
                shown(path)
            );
            return Err(io::Error::new(io::ErrorKind::TimedOut, why));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Takes the lock at `path` together with any number of others who take it so, unless somebody has it alone:
/// `Ok(None)`. It is kept as [`lock`]'s.
pub fn try_lock_shared(path: &Path) -> io::Result<Option<Lock>> {
    let f = open_lock_file(path)?;
    match f.try_lock_shared() {
        Ok(()) => Ok(Some(Lock(f, Opened::at(path)))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Takes the lock at `path` if nobody holds it; `Ok(None)` if another process does.
pub fn try_lock(path: &Path) -> io::Result<Option<Lock>> {
    let f = open_lock_file(path)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(Lock(f, Opened::at(path)))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// The lock file at `path`, opened to look at who holds it. Only a file: a pipe by that name would be waited for without end.
///
/// # Errors
/// It is not there, cannot be opened, or is no file.
pub fn open_lock_to_look(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        o.custom_flags(libc::O_NONBLOCK);
    }
    let file = o.open(path)?;
    match file.metadata()?.is_file() {
        true => Ok(file),
        false => Err(io::Error::other("it is not a file")),
    }
}

/// The named pipe at `path`, opened for reading. Neither this nor a read of it waits: a read of nothing is `Ok(0)` while
/// nobody has it open for writing, and [`io::ErrorKind::WouldBlock`] while somebody has.
///
/// # Errors
/// It is not there, cannot be opened, or is something else.
pub fn open_pipe(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt as _, OpenOptionsExt as _};
        let mut o = OpenOptions::new();
        o.read(true).custom_flags(libc::O_NONBLOCK);
        let file = o.open(path)?;
        if file.metadata()?.file_type().is_fifo() {
            return Ok(file);
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Err(io::Error::other("it is neither a file nor a named pipe"))
}

/// Whether `file`, opened by the name `path`, is what has that name still: a lock on one whose folder got another name
/// meanwhile, or was deleted, keeps nobody out. On Windows nothing with an open file in it can be renamed.
#[must_use]
pub fn still_at(file: &File, path: &Path) -> bool {
    imp::still_at(file, path)
}

/// Whether somebody holds the lock at `path`. Any number may look at once without seeing each other, and a look makes no
/// file. Who takes the lock in that moment with [`try_lock`] is refused, though nobody holds it.
///
/// # Errors
/// The file cannot be looked at.
pub fn held(path: &Path) -> io::Result<bool> {
    let f = match open_lock_to_look(path) {
        // A file where its folder would be has none in it either.
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(false);
        }
        f => f?,
    };
    match f.try_lock_shared() {
        // As a [`Lock`] is let go of.
        Ok(()) => f.unlock().map(|()| false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Creates `path` and the parents it lacks, each open to this user only (mode 0700 on Unix; on Windows as the folder it
/// is made in has it, and doze's home is in the person's own profile). A directory that exists stays as it is. What doze
/// makes of its home and in it is made here: whichever program comes first, the home is private from its first moment.
pub fn create_private(path: &Path) -> io::Result<()> {
    imp::create_private(path)
}

/// Creates `path` (and its parents, as [`create_private`]) and makes `path` itself open to this user only: mode 0700 on
/// Unix; on Windows a protected ACL (nothing inherited) granting only this user and SYSTEM. An existing directory is
/// narrowed too.
pub fn private_dir(path: &Path) -> io::Result<()> {
    create_private(path)?;
    imp::make_private(path)
}

/// Writes `bytes` to `path` (replacing it) so that only this user can read it, for an engine config that carries a
/// password: mode 0600 on Unix, the file made private before anything is written to it on Windows. An existing file is
/// narrowed too.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    imp::write_private(path, bytes)
}

/// Writes `bytes` to `path` as a program this user can run (mode 0755 on Unix; Windows has no such bit, so it is a plain
/// write): a script that stands in for a program, as the desktop app's fixtures put a stand-in `doze` in place.
pub fn write_executable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::write(path, bytes)?;
    imp::make_executable(path)
}

/// Writes the script `text` to `path` as a program that is started at once, by a process with threads that start others. A
/// child writes it: while this process has the file open for writing, so has, for a moment, a child that another thread
/// starts, and Linux then refuses to run the file ("Text file busy", CI runs 44817619661 and 52043400774).
pub fn write_script(path: &Path, text: &str) -> io::Result<()> {
    use io::Write as _;
    if cfg!(windows) {
        return write_executable(path, text.as_bytes());
    }
    let mut child = crate::start::program("/bin/sh")
        .args(["-c", "cat > \"$0\" && chmod 755 \"$0\""])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let wrote = child
        .stdin
        .take()
        .map(|mut to| to.write_all(text.as_bytes()));
    if !child.wait()?.success() {
        return Err(io::Error::other(format!(
            "{} was not written",
            path.display()
        )));
    }
    wrote.unwrap_or(Ok(()))
}

/// Makes `dst` a copy of the directory `src`: copy-on-write where the filesystem supports it (APFS clonefile, btrfs
/// and XFS reflinks), a plain copy otherwise. `dst` must not exist; its parent must.
pub fn clone_dir(src: &Path, dst: &Path) -> io::Result<()> {
    if dst.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", dst.display()),
        ));
    }
    if !src.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is not a directory", src.display()),
        ));
    }
    imp::clone_dir(src, dst)
}

/// Clears the group and other write bits of `path` and, for a folder, of everything under it (links are left alone),
/// so nobody but this user can change an unpacked binary in place. A no-op on Windows, where the profile's ACL already
/// keeps other users out.
pub fn drop_shared_write(path: &Path) -> io::Result<()> {
    imp::drop_shared_write(path)
}

/// The permission bits of `path` (not following a link) on Unix, setuid, setgid and sticky included; `None` on
/// Windows or when it cannot be read.
pub fn mode(path: &Path) -> Option<u32> {
    imp::mode(path)
}

/// The identity of the file at `path` on its volume: the inode on Unix, the file index on Windows. A file replaced by a
/// rename has a new one even when its time and size are the same as the old one's. `None` when it cannot be read.
pub fn file_id(path: &Path) -> Option<u64> {
    imp::file_id(path)
}

/// Runs `cp` (no shell) and turns a failure into an error carrying its message.
#[cfg(unix)]
fn run_cp(args: &[&std::ffi::OsStr]) -> io::Result<()> {
    let out = crate::start::program("cp")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()?;
    if out.status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "cp: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    )))
}

/// Opens `path` for writing (appending, or truncating), creating it with `mode`, and refuses a symlink at `path`
/// (`O_NOFOLLOW`): a file root writes in a shared folder is never written through a link someone put in its place.
/// Unix only; elsewhere an ordinary open.
pub fn open_nofollow(path: &Path, append: bool, mode: u32) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).write(true);
    if append {
        o.append(true);
    } else {
        o.truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(mode).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    let _ = mode;
    o.open(path)
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn a_lock_that_stays_held_is_not_waited_for_without_end() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("x.lock");
        let held = lock(&at).unwrap();
        let from = Instant::now();
        let why = lock_within(&at, Duration::from_millis(300)).unwrap_err();
        assert_eq!(why.kind(), io::ErrorKind::TimedOut);
        assert!(why.to_string().contains("x.lock locked for"), "{why}");
        assert!(from.elapsed() >= Duration::from_millis(300));
        let after = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        });
        assert!(lock(&at).is_ok());
        after.join().unwrap();
    }

    /// A program that starts has a copy of every open file until it runs, and a copy keeps a lock that is only closed.
    #[test]
    fn a_lock_that_is_let_go_is_free_whoever_has_a_copy_of_its_file() {
        let at = std::env::temp_dir().join(format!("dz-let-go-{}", std::process::id()));
        for take in [try_lock, try_lock_shared] {
            let held = take(&at).unwrap().unwrap();
            let copy = held.0.try_clone().unwrap();
            assert!(try_lock(&at).unwrap().is_none());
            drop(held);
            assert!(try_lock(&at).unwrap().is_some());
            drop(copy);
        }
        std::fs::remove_file(&at).unwrap();
    }
}

#[cfg(all(test, unix))]
mod nofollow_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_symlink_is_refused_and_a_new_file_gets_its_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("dz-nofollow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.join("real");
        let mut f = open_nofollow(&real, false, 0o600).unwrap();
        f.write_all(b"x").unwrap();
        assert_eq!(
            std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let link = dir.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(
            open_nofollow(&link, true, 0o600).is_err(),
            "a link is never written through"
        );
        assert_eq!(std::fs::read(&real).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
