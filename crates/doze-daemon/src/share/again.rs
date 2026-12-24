//! doze's daemon for shared containers, started again after a crash by the daemons of the stacks that use it. Each keeps
//! one idle connection to it, and the connection's end is how it hears. What the end means is read from what the
//! daemon left:
//!
//! | Its lock | Its pid file | It | Then |
//! |----------|--------------|-----|------|
//! | held     | –            | is still stopping | looked at again |
//! | free     | gone         | was stopped on purpose, which is what removes the file | left alone; the next start that needs it starts it, and one started in its place is watched |
//! | free     | there        | crashed | started again after 1 s, doubling to 30 s |
//!
//! Several stacks see the same crash. Each waits its own second and then asks for it to be there, under its stack lock:
//! the first starts it, the others find it running.

use super::hidden::{Hidden, Left};
use crate::Daemon;
use doze_engine::stack::BoxFuture;
use std::time::Duration;
use tokio::time::Instant;

const FIRST: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(30);
/// One that ran this long before it crashed is not one that crashes as it starts.
const LIVED: Duration = Duration::from_secs(60);
/// How often one that is still stopping is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// How long before the next start of something that keeps crashing.
#[derive(Debug)]
struct Backoff(Duration);

impl Backoff {
    fn next(&mut self) -> Duration {
        let now = self.0;
        self.0 = (now * 2).min(MOST);
        now
    }

    /// It ran for `lived` since it was last started.
    fn ran(&mut self, lived: Duration) {
        if lived >= LIVED {
            self.0 = FIRST;
        }
    }
}

/// The daemon, as this watches it.
pub(super) trait Watched: Send + Sync {
    /// Connects, starting nothing, and stays connected until it goes; how long that was. `None`: there was nobody.
    fn until_gone(&self) -> BoxFuture<'_, Option<Duration>>;
    /// What the one that is gone left behind.
    fn left(&self) -> Left;
    /// It is there again: found, or started.
    fn start(&self) -> BoxFuture<'_, Result<(), String>>;
    /// Another one is there than before.
    fn back(&self) -> BoxFuture<'_, ()>;
    /// Until something here needed it and had it started, or somebody else did.
    fn needed(&self) -> BoxFuture<'_, ()>;
    fn say(&self, line: &str);
}

/// Watches it for as long as this stack's daemon runs.
async fn keep(it: &impl Watched) {
    let mut backoff = Backoff(FIRST);
    loop {
        if let Some(lived) = it.until_gone().await {
            backoff.ran(lived);
        }
        match it.left() {
            Left::Running => tokio::time::sleep(LOOK_EVERY).await,
            Left::Stopped => {
                it.needed().await;
                it.back().await;
            }
            Left::Crashed => {
                let wait = backoff.next();
                it.say(&format!(
                    "the daemon that runs them is gone; starting it again in {}s",
                    wait.as_secs()
                ));
                tokio::time::sleep(wait).await;
                match it.start().await {
                    Ok(()) => it.back().await,
                    Err(why) => it.say(&why),
                }
            }
        }
    }
}

/// Has the daemon of the shared containers `d` uses started again when it crashes, until this is dropped; `None` for a
/// stack that uses none.
pub(crate) fn watch(d: &Daemon) -> Option<Watch> {
    let it = Theirs {
        hidden: d.inner.uses.values().next()?.hidden.clone(),
        stack: d.clone(),
    };
    Some(Watch(tokio::spawn(async move { keep(&it).await })))
}

/// The task of [`watch`].
pub(crate) struct Watch(tokio::task::JoinHandle<()>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The daemon that has the parts of `stack`.
struct Theirs {
    hidden: Hidden,
    stack: Daemon,
}

impl Watched for Theirs {
    fn until_gone(&self) -> BoxFuture<'_, Option<Duration>> {
        Box::pin(async {
            let from = Instant::now();
            self.hidden.stay().await.ok()?;
            Some(from.elapsed())
        })
    }

    fn left(&self) -> Left {
        self.hidden.left()
    }

    fn start(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            let hidden = self.hidden.clone();
            super::hidden::apart(move || hidden.connect())
                .await
                .map(drop)
        })
    }

    fn needed(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.hidden.needed())
    }

    fn back(&self) -> BoxFuture<'_, ()> {
        Box::pin(super::moved::settle(&self.stack))
    }

    fn say(&self, line: &str) {
        super::hidden::say(line);
    }
}

#[cfg(test)]
#[path = "again_tests.rs"]
mod tests;
