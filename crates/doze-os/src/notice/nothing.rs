//! A system that this is not built for.

use super::Tell;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct Notice;

impl Notice {
    #[allow(clippy::needless_pass_by_value)] // WHY: the same shape as where it is kept
    pub(super) fn new(_: Tell) -> io::Result<Notice> {
        Err(io::Error::other("doze does not ask this system for it"))
    }

    #[allow(clippy::unused_self)] // WHY: the same shape as where it is used
    pub(super) fn cover(&mut self, _: &[PathBuf], _: &[PathBuf]) -> io::Result<bool> {
        Ok(false)
    }
}

pub(super) fn untold(_: &Path) -> bool {
    false
}
