//! A project's data in one file, and back (`doze backup`, `doze restore`).
//!
//! - [`manifest`]: what a backup says of itself; [`written`] and [`opened`]: the file, a plain tar.
//! - [`copy`]: a block's data out of its places into such a file; [`replace`]: the other way.
//! - [`note`]: what a restore is replacing, on the disk while it does, so that one stopped halfway is put back.
//! - [`shelf`]: where the backups of a project are.
//!
//! Nothing here stops or starts a block: the caller has seen to it that nobody writes (the daemons' `hold` op). It blocks.

pub mod copy;
pub mod given_up;
mod holder;
pub mod manifest;
pub mod note;
pub mod opened;
pub mod replace;
mod settled;
pub mod shelf;
mod spot;
pub mod written;

#[cfg(unix)]
pub use doze_volume_copy::mounted::{LOOKS, helper};
pub use doze_volume_copy::{Engine, STOPPED, Stop};
pub use holder::PUTTING_BACK;
pub use spot::{Place, Spot};
