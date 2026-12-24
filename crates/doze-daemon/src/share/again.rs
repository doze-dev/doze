//! doze's daemon for shared containers, started again after a crash by the daemons of the stacks that use it. Each keeps
//! one idle connection to it, and the connection's end is how it hears. What the end means is read from what the
//! daemon left:
//!
//! | Its lock | Its pid file | It | Then |
//! |----------|--------------|-----|------|
//! | held     | –            | is still stopping, or another stack starts it already | waited for, and what the apps here use is asked for again |
//! | free     | gone         | was stopped on purpose, which is what removes the file | left alone; the next start that needs it starts it, and one started in its place is watched |
//! | free     | there        | crashed | started again at once, then after 1 s, doubling to 30 s |
//!
//! Several stacks see the same crash. Each asks for it to be there, under its stack lock: the first starts it, the others
//! find it running.
//!
//! At once, because nobody holds the ports of its containers meanwhile. When it is not back in [`GRACE`], or cannot be
//! started, the apps that were given those ports are stopped ([`super::moved`]).

use super::hidden::{Hidden, Left};
use super::moved::Waiting;
use crate::Daemon;
use doze_engine::stack::BoxFuture;
use std::time::Duration;
use tokio::time::Instant;

const FIRST: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(30);
/// How long the apps wait for one that was stopped or is starting: a newer doze stops one to put its own there.
const GRACE: Duration = Duration::from_secs(10);
/// One that ran this long before it crashed is not one that crashes as it starts.
const LIVED: Duration = Duration::from_secs(60);
/// How often one that is still stopping or starting is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// How long before the next start of something that keeps crashing: nothing the first time.
#[derive(Debug, Default)]
struct Backoff(Duration);

impl Backoff {
    fn next(&mut self) -> Duration {
        let now = self.0;
        self.0 = (now * 2).clamp(FIRST, MOST);
        now
    }

    /// It ran for `lived` since it was last started.
    fn ran(&mut self, lived: Duration) {
        if lived >= LIVED {
            self.0 = Duration::ZERO;
        }
    }
}

/// The daemon, as this watches it.
pub(super) trait Watched: Send + Sync {
    /// Connects, starting nothing, and stays connected until it goes; how long that was. `None`: there was nobody.
    fn until_gone(&self) -> BoxFuture<'_, Option<Duration>>;
    /// What the one that is gone left behind.
    fn left(&self) -> Left;
    /// Until one that is stopping or starting has: it serves, or is gone.
    fn settled(&self) -> BoxFuture<'_, ()>;
    /// It is there again: found, or started.
    fn start(&self) -> BoxFuture<'_, Result<(), String>>;
    /// Another one is there than before.
    fn back(&self) -> BoxFuture<'_, ()>;
    /// There is none, and there may be none for a while: `why`.
    fn absent<'a>(&'a self, why: &'a str) -> BoxFuture<'a, ()>;
    /// Until something here needed it and had it started, or somebody else did.
    fn needed(&self) -> BoxFuture<'_, ()>;
    fn say(&self, line: &str);
}

/// Watches it for as long as this stack's daemon runs.
async fn keep(it: &impl Watched) {
    let mut backoff = Backoff::default();
    loop {
        if let Some(lived) = it.until_gone().await {
            backoff.ran(lived);
        }
        match it.left() {
            Left::Running => {
                in_time(it, it.settled(), "the daemon that runs them is not back").await;
                it.back().await;
            }
            Left::Stopped => {
                in_time(it, it.needed(), "the daemon that runs them was stopped").await;
                it.back().await;
            }
            Left::Crashed => {
                let wait = backoff.next();
                it.say(&match wait.as_secs() {
                    0 => "the daemon that runs them is gone; starting it again".to_owned(),
                    s => format!("the daemon that runs them is gone; starting it again in {s}s"),
                });
                tokio::time::sleep(wait).await;
                match in_time(it, it.start(), "the daemon that runs them is not back").await {
                    Ok(()) => it.back().await,
                    Err(why) => it.absent(&why).await,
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
        waiting: Waiting::default(),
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
    waiting: Waiting,
}

/// What `back` answers, with the apps told `why` when that takes longer than they may wait.
async fn in_time<T>(it: &impl Watched, mut back: BoxFuture<'_, T>, why: &str) -> T {
    match tokio::time::timeout(GRACE, &mut back).await {
        Ok(said) => said,
        Err(_) => {
            it.absent(why).await;
            back.await
        }
    }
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

    fn settled(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            loop {
                tokio::time::sleep(LOOK_EVERY).await;
                if self.hidden.serves() || self.hidden.left() != Left::Running {
                    return;
                }
            }
        })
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
        Box::pin(self.waiting.settle(&self.stack))
    }

    fn absent<'a>(&'a self, why: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.waiting.absent(&self.stack, why))
    }

    fn say(&self, line: &str) {
        super::hidden::say(line);
    }
}

#[cfg(test)]
#[path = "again_tests.rs"]
mod tests;
