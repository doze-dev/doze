//! A project's data in one file, and back (`doze backup`, `doze restore`).
//!
//! - [`manifest`]: what a backup says of itself; [`written`] and [`opened`]: the file, a plain tar.
//! - [`copy`]: a block's data out of its places into such a file; [`replace`]: the other way.
//! - [`note`]: what a restore is replacing, on the disk while it does, so that one stopped halfway is put back.
//! - [`shelf`]: where the backups of a project are.
//!
//! Nothing here stops or starts a block: the caller has seen to it that nobody writes (the daemons' `hold` op). It blocks.

pub mod copy;
mod engine;
mod folder;
pub mod given_up;
mod holder;
mod links;
pub mod manifest;
#[cfg(unix)]
mod mounted;
#[cfg(not(unix))]
#[path = "mounted_off.rs"]
mod mounted;
pub mod note;
pub mod opened;
#[cfg(unix)]
mod program;
pub mod replace;
mod settled;
pub mod shelf;
mod spot;
mod walk;
pub mod written;

pub use engine::Engine;
pub use holder::PUTTING_BACK;
#[cfg(unix)]
pub use mounted::helper;
pub use spot::{Place, Spot};

/// Asked between two pieces of a copy: `true` ends it there.
pub type Stop<'a> = &'a dyn Fn() -> bool;

/// What a copy that was told to stop fails with.
pub const STOPPED: &str = "stopped";

/// Reads until it is told to stop.
pub(crate) struct Until<'a, R> {
    pub(crate) from: R,
    pub(crate) stop: Stop<'a>,
}

impl<R: std::io::Read> std::io::Read for Until<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.stop)() {
            return Err(std::io::Error::other(STOPPED));
        }
        self.from.read(buf)
    }
}
