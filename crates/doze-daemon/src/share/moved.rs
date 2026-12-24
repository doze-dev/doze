//! A shared container that is reached another way after its daemon was started again: another address, or a new
//! password. The apps that are awake were wired with the old one, and whoever listens there now is a stranger. So they
//! are stopped. A new start is refused by [`super::using`] with what to do.

use super::fresh::{stay_stopped, stop_users};
use super::using::{Part, Refused};
use crate::Daemon;

/// Asks again for each part this stack uses, now that the daemon that has them is another one.
pub(super) async fn settle(d: &Daemon) {
    for part in d.inner.uses.values() {
        if let Some(why) = lost(part).await {
            let (stopped, failed) = match stop_users(d, part.block()).await {
                Ok(stopped) => (stopped, String::new()),
                Err((stopped, why)) => (stopped, format!(". {why}")),
            };
            super::hidden::say(&format!("{why}{}{failed}", stay_stopped(&stopped)));
        }
    }
}

/// Why nothing that runs may go on with `part`; `None` when it is where it was, or nobody could be asked: then the
/// daemon is gone again, and this is asked once more when it is back.
async fn lost(part: &Part) -> Option<String> {
    match part.still().await {
        Ok(true) | Err(Refused::Unreached(_)) => None,
        Ok(false) => Some(part.moved()),
        Err(Refused::Answered(why)) => Some(why),
    }
}
