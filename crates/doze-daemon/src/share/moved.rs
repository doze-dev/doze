//! The apps that were given the address of a shared container, when it is not to be had there. They go on dialling it
//! whoever listens there by then, and offer them their password. So they are stopped:
//!
//! | The daemon that runs the container | The apps |
//! |------------------------------------|----------|
//! | does not come back | stopped, and woken when it is back |
//! | says it cannot have it there (another program has the port) | the same |
//! | has it at another address | stopped, and stay so: a start is refused with what to do |

use super::users::{stay_stopped, stop_users, stopped_until};
use super::using::{Refused, Share};
use crate::Daemon;
use doze_engine::Cause;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often one that cannot be had is asked for again.
const AGAIN: Duration = Duration::from_secs(2);

/// What was stopped and is to be woken, by the block that names the shared container.
#[derive(Debug, Default)]
pub(super) struct Waiting(Mutex<BTreeMap<String, BTreeSet<String>>>);

/// Where a shared container is now.
enum Now {
    /// Where it was.
    There,
    Moved(String),
    Refused(String),
    /// Nobody could be asked.
    Unknown,
}

impl Waiting {
    /// The daemon that runs them does not come back, for now: `why`.
    pub(super) async fn absent(&self, d: &Daemon, why: &str) {
        for share in d.inner.uses.values() {
            self.stop(d, share, why, stopped_until).await;
        }
    }

    /// Asks again for each, now that the daemon that runs them is another one, until each is had or is somewhere else,
    /// or that daemon is gone too.
    pub(super) async fn settle(self: &Arc<Self>, d: &Daemon) {
        loop {
            let mut refused = false;
            for share in d.inner.uses.values() {
                match now(share).await {
                    Now::There => self.wake(d, share.block()),
                    Now::Moved(why) => {
                        self.stop(d, share, &why, stay_stopped).await;
                        crate::lock(&self.0).remove(share.block());
                    }
                    Now::Refused(why) => {
                        refused = true;
                        self.stop(d, share, &why, stopped_until).await;
                    }
                    Now::Unknown => {}
                }
            }
            if !refused {
                return;
            }
            tokio::time::sleep(AGAIN).await;
        }
    }

    async fn stop(&self, d: &Daemon, share: &Share, why: &str, said: fn(&[String]) -> String) {
        let (stopped, failed) = match stop_users(d, share.block()).await {
            Ok(stopped) => (stopped, String::new()),
            Err((stopped, why)) => (stopped, format!(". {why}")),
        };
        if !stopped.is_empty() || !failed.is_empty() {
            super::hidden::say(&format!("{why}{}{failed}", said(&stopped)));
        }
        self.keep(share.block(), stopped);
    }

    /// `stopped` are to be woken once `block` is there.
    pub(super) fn keep(&self, block: &str, stopped: Vec<String>) {
        if !stopped.is_empty() {
            let mut waiting = crate::lock(&self.0);
            waiting.entry(block.to_owned()).or_default().extend(stopped);
        }
    }

    /// Wakes what was stopped for `block`, and does not wait for it: a start may have to wait for what the caller does
    /// next.
    pub(super) fn wake(&self, d: &Daemon, block: &str) {
        let stopped = crate::lock(&self.0).remove(block).unwrap_or_default();
        if stopped.is_empty() {
            return;
        }
        let (d, block) = (d.clone(), block.to_owned());
        tokio::spawn(async move {
            for name in stopped {
                super::hidden::say(&match d.engine().wake(&name, Cause::Command).await {
                    Ok(_) => format!("{block} is there again, and {name} runs again"),
                    Err(why) => format!("{block} is there again, but {name}: {why}"),
                });
            }
        });
    }
}

async fn now(share: &Share) -> Now {
    match share.still().await {
        Ok(true) => Now::There,
        Ok(false) => Now::Moved(share.moved()),
        Err(Refused::Unreached(_)) => Now::Unknown,
        Err(Refused::Answered(why) | Refused::NotAUser(why)) => Now::Refused(why),
    }
}
