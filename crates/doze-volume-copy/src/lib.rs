//! What is in a volume of the containers engine, or in a folder of this machine, as a tar, and back.
//!
//! - [`mounted`]: volumes held open by a container of doze's own while nothing else uses them.
//! - `as_made`: whether anything was written into a volume, or it is as the image has it.
//! - [`folder`]: a folder packed, and a tar unpacked into one without following it anywhere else.
//! - [`walk`]: whether a tar that goes by is a whole one.
//!
//! Nothing here stops or starts what uses a volume: the caller has seen to it that nobody writes. It blocks.

#[cfg(unix)]
pub mod as_made;
mod engine;
pub mod folder;
mod links;
#[cfg(unix)]
pub mod mounted;
#[cfg(not(unix))]
#[path = "mounted_off.rs"]
pub mod mounted;
#[cfg(unix)]
mod program;
pub mod walk;

pub use engine::Engine;

/// Asked between two pieces of a copy: `true` ends it there.
pub type Stop<'a> = &'a dyn Fn() -> bool;

/// What a copy that was told to stop fails with.
pub const STOPPED: &str = "stopped";

/// Reads until it is told to stop.
pub struct Until<'a, R> {
    pub from: R,
    pub stop: Stop<'a>,
}

impl<R> std::fmt::Debug for Until<'_, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Until")
    }
}

impl<R: std::io::Read> std::io::Read for Until<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.stop)() {
            return Err(std::io::Error::other(STOPPED));
        }
        self.from.read(buf)
    }
}
