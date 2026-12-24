//! The apps that were given the address of a shared container, when it is not to be had there. They go on dialling it
//! whoever listens there by then, and offer them their password. So they are stopped:
//!
//! | The daemon that has the part | The apps |
//! |------------------------------|----------|
//! | does not come back           | stopped, and woken when it is back |
//! | says it cannot have the part there (another program has the port) | the same |
//! | has it another way: another address, a new password | stopped, and stay so: a start is refused with what to do |

use super::fresh::{stay_stopped, stop_users, stopped_until};
use super::using::{Part, Refused};
use crate::Daemon;
use doze_engine::Cause;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::Duration;

/// How often a part that cannot be had is asked for again.
const AGAIN: Duration = Duration::from_secs(2);

/// What was stopped for want of its part, by the block that asks for the part.
#[derive(Debug, Default)]
pub(super) struct Waiting(Mutex<BTreeMap<String, BTreeSet<String>>>);

/// Where a part is now.
enum Now {
    /// Where it was.
    There,
    Moved(String),
    Refused(String),
    /// Nobody could be asked.
    Unknown,
}

impl Waiting {
    /// The daemon that has the parts of `d` does not come back, for now: `why`.
    pub(super) async fn absent(&self, d: &Daemon, why: &str) {
        for part in d.inner.uses.values() {
            self.stop(d, part, why, stopped_until).await;
        }
    }

    /// Asks again for each part, now that the daemon that has them is another one, until each is had or is somewhere
    /// else, or that daemon is gone too.
    pub(super) async fn settle(&self, d: &Daemon) {
        loop {
            let mut refused = false;
            for part in d.inner.uses.values() {
                match now(part).await {
                    Now::There => self.wake(d, part).await,
                    Now::Moved(why) => {
                        self.stop(d, part, &why, stay_stopped).await;
                        crate::lock(&self.0).remove(part.block());
                    }
                    Now::Refused(why) => {
                        refused = true;
                        self.stop(d, part, &why, stopped_until).await;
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

    async fn stop(&self, d: &Daemon, part: &Part, why: &str, said: fn(&[String]) -> String) {
        let (stopped, failed) = match stop_users(d, part.block()).await {
            Ok(stopped) => (stopped, String::new()),
            Err((stopped, why)) => (stopped, format!(". {why}")),
        };
        if !stopped.is_empty() || !failed.is_empty() {
            super::hidden::say(&format!("{why}{}{failed}", said(&stopped)));
        }
        let mut waiting = crate::lock(&self.0);
        let of = waiting.entry(part.block().to_owned()).or_default();
        of.extend(stopped);
    }

    async fn wake(&self, d: &Daemon, part: &Part) {
        let stopped = crate::lock(&self.0).remove(part.block());
        for name in stopped.unwrap_or_default() {
            super::hidden::say(&match d.engine().wake(&name, Cause::Command).await {
                Ok(_) => format!("{} is there again, and {name} runs again", part.block()),
                Err(why) => format!("{} is there again, but {name}: {why}", part.block()),
            });
        }
    }
}

async fn now(part: &Part) -> Now {
    match part.still().await {
        Ok(true) => Now::There,
        Ok(false) => Now::Moved(part.moved()),
        Err(Refused::Answered(why)) => Now::Refused(why),
        Err(Refused::Unreached(_)) => Now::Unknown,
    }
}
