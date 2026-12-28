//! Renaming a folder that others may be at work in. Windows renames none with an open file in it, whoever has it open: a lock
//! that this process holds there is in its own way, and one that another holds keeps the folder where it is. Elsewhere a folder
//! moves with what is open in it, and the locks are held through it.

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The lock files that this process has open.
static OPEN: Mutex<Vec<(u64, PathBuf)>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static AS_WINDOWS: Cell<bool> = const { Cell::new(false) };
}

fn open() -> MutexGuard<'static, Vec<(u64, PathBuf)>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A lock file is open for as long as this is kept: [`rename_folder`] knows of it.
#[derive(Debug)]
pub struct Opened(u64);

impl Opened {
    #[must_use]
    pub fn at(path: &Path) -> Opened {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        open().push((n, path.to_path_buf()));
        Opened(n)
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        open().retain(|(n, _)| *n != self.0);
    }
}

/// Whether a folder can be renamed with a file open in it: not on Windows.
#[must_use]
pub fn moves_open() -> bool {
    !cfg!(windows) && !AS_WINDOWS.get()
}

/// For tests: whether this thread keeps to what Windows allows ([`moves_open`]) on any system.
pub fn keep_to_windows(so: bool) {
    AS_WINDOWS.set(so);
}

/// How often, and how long apart, Windows is asked again: a virus scanner or an indexer has a file open for a moment, and so
/// has another doze that waited for a lock in it and now goes away.
const TRIES: u32 = 6;
const BETWEEN: Duration = Duration::from_millis(50);

/// Whether Windows refused for a file that is open. The second has no kind in `std`.
fn in_the_way(e: &io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    e.kind() == io::ErrorKind::PermissionDenied
        || cfg!(windows) && e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

/// Renames the folder `from` to `to`. Where no open file may be in it ([`moves_open`]) one of this process's own locks there is
/// an error at once that names it: waiting would not help.
///
/// # Errors
/// It could not be renamed.
pub fn rename_folder(from: &Path, to: &Path) -> io::Result<()> {
    if !moves_open()
        && let Some((_, ours)) = open().iter().find(|(_, file)| file.starts_with(from))
    {
        let what = format!("this doze has {} open itself", ours.display());
        return Err(io::Error::other(what));
    }
    let mut left = if cfg!(windows) { TRIES } else { 1 };
    loop {
        left -= 1;
        match std::fs::rename(from, to) {
            Err(e) if in_the_way(&e) && left > 0 => {
                std::thread::sleep(BETWEEN);
            }
            done => return done,
        }
    }
}
