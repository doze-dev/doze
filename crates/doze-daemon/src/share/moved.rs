//! The apps that were given the address of a shared container, when it is not to be had there. They go on dialling it
//! whoever listens there by then, and offer them their password. So they are stopped:
//!
//! | The daemon that runs the container | The apps |
//! |------------------------------------|----------|
//! | does not come back | stopped, and woken when it is back |
//! | says it cannot have it there (another program has the port) | the same |
//! | has it at another address, or with other settings than this project has | stopped, and stay so: a start is refused with what to do |
//!
//! How they are woken: [`super::brought_back`].

use super::brought_back::BroughtBack;
use super::hidden::Left;
use super::users::{stay_stopped, stop_users, stopped_until};
use super::using::{Refused, Share};
use crate::Daemon;
use doze_control::InstanceView;
use doze_engine::State;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

/// How long until one that cannot be had is asked for again, the first time and at most: it doubles. Its daemon says at once
/// when it has it ([`Waiting::there`]), so this is for what that misses.
pub(super) const AGAIN: Duration = Duration::from_secs(2);
pub(super) const AT_MOST: Duration = Duration::from_secs(30);

/// What was stopped and is to be woken, and which of the shared containers that waits for.
#[derive(Debug, Default)]
pub(crate) struct Waiting {
    pub(super) stopped: Arc<BroughtBack>,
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
            self.stop(d, share, why).await;
        }
    }

    /// The daemon that runs them is another one: what failed is tried again now, and what is asked again is asked now.
    pub(super) fn another(&self) {
        self.stopped.at_once();
        self.there.notify_one();
    }

    /// Asks again for each, now that the daemon that runs them is another one, until each is had or is somewhere else,
    /// or that daemon is gone too.
    pub(super) async fn settle(&self, d: &Daemon) {
        let mut wait = AGAIN;
        loop {
            let before = crate::lock(&self.unsettled).clone();
            let mut unsettled = BTreeSet::new();
            for share in d.inner.uses.values() {
                match now(share).await {
                    Now::There => {
                        if before.contains(share.name()) {
                            self.stopped.at_once();
                        }
                        self.wake(d, share.block());
                    }
                    Now::Moved(why) => {
                        let said = self.gives_up(d, share, &why).await;
                        if !said.is_empty() {
                            super::hidden::say(&said);
                        }
                    }
                    Now::Refused(why) => {
                        unsettled.insert(share.name().to_owned());
                        self.stop(d, share, &why).await;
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

    async fn stop(&self, d: &Daemon, share: &Share, why: &str) {
        let (stopped, failed) = match self.stop_users(d, share.block()).await {
            Ok(stopped) => (stopped, String::new()),
            Err((stopped, why)) => (stopped, format!(". {why}")),
        };
        if !stopped.is_empty() || !failed.is_empty() {
            super::hidden::say(&format!("{why}{}{failed}", stopped_until(&stopped)));
        }
    }

    /// `share` is not to be had again before somebody changes something: what uses it is stopped and waits no more. What to
    /// say, also of what was stopped before, which was said to be so until the container is back; empty: nothing was.
    pub(super) async fn gives_up(&self, d: &Daemon, share: &Share, why: &str) -> String {
        let stopped = self.stop_users(d, share.block()).await;
        let failed = stopped.err().map(|(_, why)| format!(". {why}"));
        let waited = self.stopped.forget(d, share.block());
        if waited.is_empty() && failed.is_none() {
            return String::new();
        }
        let failed = failed.unwrap_or_default();
        format!("{why}{}{failed}", stay_stopped(&waited))
    }

    /// What uses `block`, stopped, to be woken once what it uses is there. Those; on a failure also why. One that a person
    /// put to sleep meanwhile is not among them.
    pub(super) async fn stop_users(
        &self,
        d: &Daemon,
        block: &str,
    ) -> Result<Vec<String>, (Vec<String>, String)> {
        let since = self.stopped.moment();
        match stop_users(d, block).await {
            Ok(stopped) => Ok(self.stopped.keep(d, since, stopped)),
            Err((stopped, why)) => Err((self.stopped.keep(d, since, stopped), why)),
        }
    }

    /// A person puts `name` to sleep, or all when it is empty: it waits for nothing. Said before it is stopped, which then
    /// ends a start that was under way, and after, for what was stopped at the same time for want of a container.
    pub(crate) async fn put_to_sleep(&self, name: &str) {
        self.stopped.put_to_sleep(name).await;
    }

    /// Whether anything is.
    pub(super) fn any(&self, d: &Daemon) -> bool {
        self.stopped.any(d)
    }

    /// Wakes what was stopped and uses `block`, which is there, and does not wait for it: a start may have to wait for what
    /// the caller does next.
    pub(super) fn wake(&self, d: &Daemon, block: &str) {
        self.stopped.start(d, block);
    }
}

async fn now(share: &Share) -> Now {
    match share.still().await {
        Ok(true) => Now::There,
        Ok(false) => Now::Moved(share.moved()),
        Err(Refused::Lasting(why)) => Now::Moved(why),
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
