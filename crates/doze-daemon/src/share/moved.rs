//! The apps that were given the address of a shared container, when it is not to be had there. They go on dialling it
//! whoever listens there by then, and offer them their password. So they are stopped:
//!
//! | The daemon that runs the container | The apps |
//! |------------------------------------|----------|
//! | does not come back | stopped, and woken when it is back |
//! | says it cannot have it there (another program has the port) | the same |
//! | has it at another address | stopped, and stay so: a start is refused with what to do |

use super::hidden::Left;
use super::users::{stay_stopped, stop_users, stopped_until};
use super::using::{Refused, Share};
use crate::Daemon;
use doze_control::InstanceView;
use doze_engine::{Cause, State};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

/// How long until one that cannot be had is asked for again, the first time and at most: it doubles. Its daemon says at once
/// when it has it ([`Waiting::there`]), so this is for what that misses.
const AGAIN: Duration = Duration::from_secs(2);
const AT_MOST: Duration = Duration::from_secs(30);

/// What was stopped and is to be woken, by the block that names the shared container.
#[derive(Debug, Default)]
pub(super) struct Waiting {
    stopped: Mutex<BTreeMap<String, BTreeSet<String>>>,
    /// Those that cannot be had, or that nobody could be asked about, by their own names.
    unsettled: Mutex<BTreeSet<String>>,
    /// One of them can be, by now.
    there: Notify,
}

/// Where a shared container is now.
enum Now {
    /// Where it was.
    There,
    Moved(String),
    Refused(String),
    /// Nobody could be asked, though the daemon that runs it is there: it is slow, or just starts or leaves.
    Unknown,
    /// There is no such daemon now. The next one is asked.
    Gone,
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
        let mut wait = AGAIN;
        loop {
            let mut unsettled = BTreeSet::new();
            for share in d.inner.uses.values() {
                match now(share).await {
                    Now::There => self.wake(d, share.block()),
                    Now::Moved(why) => {
                        self.stop(d, share, &why, stay_stopped).await;
                        crate::lock(&self.stopped).remove(share.block());
                    }
                    Now::Refused(why) => {
                        unsettled.insert(share.name().to_owned());
                        self.stop(d, share, &why, stopped_until).await;
                    }
                    Now::Unknown => {
                        unsettled.insert(share.name().to_owned());
                    }
                    Now::Gone => {}
                }
            }
            let done = unsettled.is_empty();
            *crate::lock(&self.unsettled) = unsettled;
            if done {
                return;
            }
            tokio::select! {
                () = tokio::time::sleep(wait) => wait = (wait * 2).min(AT_MOST),
                () = self.there.notified() => wait = AGAIN,
            }
        }
    }

    /// The daemon that runs them says `said` of some: one that could not be had is asked for at once when it is there.
    pub(super) fn there(&self, said: &[InstanceView]) {
        let unsettled = crate::lock(&self.unsettled);
        let failed = State::Failed.as_str();
        if said
            .iter()
            .any(|v| v.state != failed && unsettled.contains(&v.name))
        {
            self.there.notify_one();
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
            let mut waiting = crate::lock(&self.stopped);
            waiting.entry(block.to_owned()).or_default().extend(stopped);
        }
    }

    /// Wakes what was stopped for `block`, and does not wait for it: a start may have to wait for what the caller does
    /// next. While the container is still getting ready nothing here could start, and nothing would try again: so it is
    /// waited for.
    pub(super) fn wake(&self, d: &Daemon, block: &str) {
        let stopped = crate::lock(&self.stopped).remove(block).unwrap_or_default();
        if stopped.is_empty() {
            return;
        }
        let share = d.inner.uses.get(block).cloned();
        let (d, block) = (d.clone(), block.to_owned());
        doze_os::task::spawn(async move {
            if let Some(share) = share {
                got_ready(&share, &stopped).await;
            }
            for name in stopped {
                super::hidden::say(&match d.engine().wake(&name, Cause::Command).await {
                    Ok(_) => format!("{block} is there again, and {name} runs again"),
                    Err(why) => format!("{block} is there again, but {name}: {why}"),
                });
            }
        });
    }
}

/// Until the container of `share` is not on its way any more: it is ready, or cannot be had, which each start says itself.
/// `stopped` waits for it.
async fn got_ready(share: &Share, stopped: &BTreeSet<String>) {
    let mut wait = AGAIN;
    let mut said = false;
    loop {
        let why = match share.had_ready().await {
            Err(Refused::NotYet(why)) => why,
            // Its daemon went meanwhile. The next one has it.
            Err(Refused::Unreached(why)) if said => why,
            _ => return,
        };
        if !std::mem::replace(&mut said, true) {
            let names: Vec<&str> = stopped.iter().map(String::as_str).collect();
            super::hidden::say(&format!("{why}. {} waits for it", names.join(", ")));
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(AT_MOST);
    }
}

async fn now(share: &Share) -> Now {
    match share.still().await {
        Ok(true) => Now::There,
        Ok(false) => Now::Moved(share.moved()),
        Err(Refused::Unreached(_)) if share.hidden.left() == Left::Running => Now::Unknown,
        Err(Refused::Unreached(_)) => Now::Gone,
        Err(Refused::Answered(why) | Refused::NotAUser(why) | Refused::NotYet(why)) => {
            Now::Refused(why)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    /// Its daemon says that it has the container: that is no reason to wait for the next try, and nothing else is one.
    #[tokio::test]
    async fn only_one_that_was_refused_and_is_there_ends_the_wait() {
        let waiting = Waiting::default();
        crate::lock(&waiting.unsettled).insert("db".to_owned());
        let view = |name: &str, state: State| InstanceView {
            name: name.to_owned(),
            state: state.as_str().to_owned(),
            ..InstanceView::default()
        };
        let soon = Duration::from_millis(20);
        waiting.there(&[view("db", State::Failed), view("other", State::Reaped)]);
        assert!(timeout(soon, waiting.there.notified()).await.is_err());
        waiting.there(&[view("db", State::Reaped)]);
        assert!(timeout(soon, waiting.there.notified()).await.is_ok());
    }
}
