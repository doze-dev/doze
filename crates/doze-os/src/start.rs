//! Making a program to start: it gets none of this process's open files but its standard ones (`doze_start` says why).

use std::ffi::OsStr;

pub use doze_start::program;

/// [`program`], as tokio's own.
#[must_use]
pub fn async_program(name: impl AsRef<OsStr>) -> tokio::process::Command {
    program(name).into()
}
