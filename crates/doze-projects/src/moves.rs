//! One doze at a time moves state folders in a home, by a lock that is in none of them (`<doze home>/locks/moves.lock`).
//!
//! The locks in a folder keep others out of it while it is looked at. Windows renames no folder with one of them open
//! ([`doze_os::fs::moves_open`]), so there they are let go of right before, and this one is held on:
//!
//! | Who comes between | Windows | Elsewhere |
//! |---|---|---|
//! | another that moves folders | waits for this lock, and looks at everything after it | the same |
//! | one that starts, or waits to | has a lock file in the folder open: the folder is not renamed | waits for the lock in the folder, then sees that it is another one's |

use doze_os::fs::{Lock, moves_open, try_lock};
use std::any::Any;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long another that moves is waited for: it may wait a few seconds itself for a folder's locks.
const WAIT: Duration = Duration::from_secs(10);
const BETWEEN: Duration = Duration::from_millis(10);

/// The lock, once nobody has it. Whoever takes it looks after that at what it is to move.
///
/// # Errors
/// It cannot be had, and why; [`io::ErrorKind::WouldBlock`]: another has it still.
pub fn alone(home: &Path) -> io::Result<Lock> {
    let locks = home.join("locks");
    let file = locks.join("moves.lock");
    let failed = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", file.display()));
    doze_os::fs::create_private(&locks).map_err(failed)?;
    let until = Instant::now() + WAIT;
    loop {
        match try_lock(&file).map_err(failed)? {
            Some(lock) => return Ok(lock),
            None if Instant::now() < until => std::thread::sleep(BETWEEN),
            None => {
                let why = "another doze moves state folders of this home now";
                return Err(io::Error::new(io::ErrorKind::WouldBlock, why));
            }
        }
    }
}

/// Whether another moves folders of `home` at this moment.
pub(crate) fn is_busy(home: &Path) -> bool {
    matches!(try_lock(&home.join("locks/moves.lock")), Ok(None))
}

/// The locks in the folders that move.
#[derive(Debug, Default)]
pub struct Held {
    taken: Vec<Lock>,
    given: Vec<Box<dyn Any + Send>>,
}

impl Held {
    /// One that the caller has of a folder: it is let go of too where that is needed.
    #[must_use]
    pub fn given(lock: impl Any + Send) -> Held {
        Held {
            taken: Vec::new(),
            given: vec![Box::new(lock)],
        }
    }

    pub(crate) fn add(&mut self, locks: Vec<Lock>) {
        self.taken.extend(locks);
    }

    /// Whether what the caller gave is held on.
    #[must_use]
    pub fn has_given(&self) -> bool {
        !self.given.is_empty()
    }

    /// Lets go of all but what the caller gave.
    pub fn only_given(&mut self) {
        self.taken.clear();
    }

    /// Right before the first rename, with [`alone`]'s lock held.
    pub(crate) fn before_rename(&mut self) {
        if !moves_open() {
            *self = Held::default();
        }
    }
}
