//! Which database clients are on this machine, for the lines ⌘K offers to copy: looked for on the hub's discovery thread
//! (a folder of PATH may be on a slow disk), and known from then on.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The clients a line is written for ([`super::client_line`]).
const CLIENTS: [&str; 5] = ["psql", "redis-cli", "valkey-cli", "mongosh", "mysql"];

/// How often: one is installed now and then.
const EVERY: Duration = Duration::from_secs(30);

/// When it was looked, and what was found.
static HERE: Mutex<(Option<Instant>, Vec<&str>)> = Mutex::new((None, Vec::new()));

/// Looks for them again when that is due.
pub(crate) fn look() {
    crate::drawing::not_here("PATH is searched");
    let mut here = HERE.lock().unwrap_or_else(PoisonError::into_inner);
    if here.0.is_some_and(|at| at.elapsed() < EVERY) {
        return;
    }
    here.0 = Some(Instant::now());
    drop(here);
    let found = |c: &&str| doze_os::which::which(c).is_some();
    let now = CLIENTS.into_iter().filter(found).collect();
    HERE.lock().unwrap_or_else(PoisonError::into_inner).1 = now;
}

/// Whether `prog` was found when it was last looked.
pub(crate) fn has(prog: &str) -> bool {
    let here = HERE.lock().unwrap_or_else(PoisonError::into_inner);
    here.1.contains(&prog)
}
