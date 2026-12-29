//! Stopping a stack whose project folder cannot be read: it is gone, or on a disk that does not answer. `doze down` finds
//! the stack by that folder, so its daemon is asked itself, through its state folder in doze's home: it stops as `doze down`
//! has it stop, and nothing is killed. `doze down --now` needs no folder that answers, and is run as it is.
#![allow(
    clippy::disallowed_methods,
    reason = "each on a thread of its own, or on the action's"
)]

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use doze_daemon::state_folder::{self, Runs};

use super::failure::Failure;
use super::halt::Halt;
use super::stack::StackAction;
use crate::{StackKey, apart};

/// How long a folder is waited for: one that answers takes a millisecond.
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

/// Whether `dir` is a folder that answers.
pub(super) fn reads(dir: &Path) -> bool {
    let (tell, told) = mpsc::channel();
    let dir = dir.to_owned();
    // It ends when the disk answers, or the computer restarts.
    apart::start("doze-desk folder", move || {
        let _ = tell.send(dir.is_dir());
    }) && told.recv_timeout(ANSWERS_WITHIN) == Ok(true)
}

/// Stops the stack `name` of `key` through its daemon, for as long as `halt` lets it.
pub(super) fn stop(name: &str, key: &StackKey, halt: &Halt) -> Result<(), Failure> {
    let (dir, says) = (key.dir().to_owned(), halt.clone());
    let work = move || match state_folder::runs(&dir) {
        Runs::Nothing => Ok(()),
        Runs::Somebody => Err(NOT_PROVEN.to_owned()),
        Runs::Daemon { pid, mark } => {
            let mut say = |line: String| says.hears(&line);
            state_folder::stop(&dir, (pid, &mark), &mut say).map(|_| ())
        }
    };
    let why = match halt.wait(work, |_| {}) {
        Ok(None | Some(Ok(()))) => return Ok(()),
        Ok(Some(Err(why))) => why,
        Err(e) => e.to_string(),
    };
    Err(Failure {
        what: StackAction::Down.failed(name),
        lines: vec![why.clone()],
        problem: why,
        ..Failure::default()
    })
}

const NOT_PROVEN: &str =
    "its daemon could not be proven to be one doze started, so nothing was stopped";

#[cfg(all(test, unix))]
#[path = "unread_tests.rs"]
mod tests;
