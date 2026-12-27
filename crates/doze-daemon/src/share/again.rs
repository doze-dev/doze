//! doze's daemon for shared containers, started again after a crash by the daemons of the stacks that use it. Each keeps
//! one idle connection to it, and the connection's end is how it hears. What the end means is read from what the
//! daemon left:
//!
//! | Its lock | Its pid file | It | Then |
//! |----------|--------------|-----|------|
//! | held     | –            | is still stopping, or another stack starts it already | waited for, and what the apps here use is asked for again |
//! | free     | gone         | was stopped, which is what removes the file, and an app here is awake that uses one, or was stopped until it is back | started again as after a crash: nothing else would, and the app only fails meanwhile |
//! | free     | gone         | was stopped, and no app here needs one | left alone; the next start that needs it starts it, and one started in its place is watched |
//! | free     | there        | crashed | started again at once, then after 1 s, doubling to 30 s |
//!
//! Several stacks see the same crash. Each asks for it to be there, under its stack lock: the first starts it, the others
//! find it running.
//!
//! At once, because nobody holds the ports of its containers meanwhile. When it is not back in [`GRACE`], cannot be
//! started, or crashed again so soon that the start waits, the apps that were given those ports are stopped
//! ([`super::moved`]).

use super::hidden::{Hidden, Left};
use super::moved::Waiting;
use super::told::Told;
use crate::Daemon;
use doze_engine::stack::BoxFuture;
use doze_os::task::boxed;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;

const FIRST: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(30);
/// How long the apps wait for one that was stopped or is starting: a newer doze stops one to put its own there.
const GRACE: Duration = Duration::from_secs(10);
/// How long a project's front waits at most for that daemon to take the project's stream: it answered this project a moment ago.
const CONNECTS: Duration = Duration::from_secs(5);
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
    /// Whether anything of this stack that uses a container of it is awake, on its way there, or stopped until it is back.
    fn in_use(&self) -> bool;
    /// Until one that is stopping or starting has: it serves, or is gone.
    fn settled(&self) -> BoxFuture<'_, ()>;
    /// Whether one is there before `wait` is over; it answers as soon as one is.
    fn serves_within(&self, wait: Duration) -> BoxFuture<'_, bool>;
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
            Left::Stopped if !it.in_use() => {
                in_time(it, it.needed(), "the daemon that runs them was stopped").await;
                it.back().await;
            }
            left @ (Left::Crashed | Left::Stopped) => {
                let wait = backoff.next();
                if wait.is_zero() {
                    it.say(if left == Left::Stopped {
                        "the daemon that runs them was stopped while apps here use them; starting it again"
                    } else {
                        "the daemon that runs them is gone; starting it again"
                    });
                } else {
                    let why = format!(
                        "the daemon that runs them is gone again; starting it in {}s",
                        wait.as_secs()
                    );
                    it.say(&why);
                    // Another stack, which counts for itself, may have it back first.
                    let (back, ()) = tokio::join!(it.serves_within(wait), it.absent(&why));
                    if back {
                        it.back().await;
                        continue;
                    }
                }
                match in_time(it, it.start(), "the daemon that runs them is not back").await {
                    Ok(()) => it.back().await,
                    Err(why) => it.absent(&why).await,
                }
            }
        }
    }
}

/// Whether the daemon that runs them has this project connected, or none was there to connect to.
#[derive(Debug)]
pub(super) struct Connects(watch::Receiver<bool>);

impl Connects {
    /// Until that is so for the first time, or for [`CONNECTS`].
    pub(super) async fn first(mut self) {
        let _ = tokio::time::timeout(CONNECTS, self.0.wait_for(|tried| *tried)).await;
    }
}

/// Has the daemon `hidden`, of the shared containers `d` uses, started again when it crashes, and does what it says is new,
/// until the first of these is dropped. A project that uses none only says goodbye, if it still has to.
pub(super) fn watch(d: &Daemon, hidden: Hidden, told: Told) -> (JoinSet<()>, Connects) {
    let mut tasks = JoinSet::new();
    if d.inner.uses.is_empty() {
        if told.owed() {
            tasks.spawn(boxed(async move { told.goodbye(&hidden).await }));
        }
        return (tasks, Connects(watch::Sender::new(true).subscribe()));
    }
    let tried = watch::Sender::new(false);
    let connects = Connects(tried.subscribe());
    let waiting = d.inner.waiting.clone();
    for one in super::renewed::by_name(d.inner.uses.values()) {
        tasks.spawn(boxed(super::renewed::keep_up(
            d.clone(),
            one,
            waiting.clone(),
        )));
    }
    let back = Arc::new(Notify::new());
    let (e, still, again) = (d.clone(), waiting.clone(), back.clone());
    tasks.spawn(boxed(async move {
        loop {
            again.notified().await;
            still.settle(&e).await;
        }
    }));
    let it = Theirs {
        hidden,
        stack: d.clone(),
        waiting,
        told,
        back,
        was_absent: AtomicBool::new(false),
        tried,
    };
    tasks.spawn(boxed(async move { keep(&it).await }));
    (tasks, connects)
}

/// The daemon that runs the shared containers of `stack`.
struct Theirs {
    hidden: Hidden,
    stack: Daemon,
    waiting: Arc<Waiting>,
    told: Told,
    /// Another one is there: where the containers are is asked again, beside what else it has to say.
    back: Arc<Notify>,
    /// There was none, and the apps were told so. Whichever is there next is another one, by whoever started it: also one
    /// that is simply found there.
    was_absent: AtomicBool,
    /// It had this project connected once, or was not there.
    tried: watch::Sender<bool>,
}

impl Theirs {
    /// Another one is there. Where the containers are may still be asked of the one before, for as long as one of them is
    /// not to be had: what waits is not left to the end of that.
    fn another(&self) {
        self.waiting.another();
        self.back.notify_one();
    }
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
            let uses = &self.stack.inner.uses;
            let project = uses.values().next()?.project();
            let stream = self.hidden.follow(project, |said| {
                // It says how they are once it counts this project among the connected ones.
                self.tried.send_replace(true);
                super::renewed::hear(uses.values(), said);
                if self.was_absent.swap(false, Ordering::SeqCst) {
                    self.another();
                }
                self.waiting.there(said);
            });
            let (stream, _) = tokio::join!(stream, self.told.tell(&self.hidden));
            self.tried.send_replace(true);
            stream.ok()?;
            Some(from.elapsed())
        })
    }

    fn left(&self) -> Left {
        self.hidden.left()
    }

    fn in_use(&self) -> bool {
        let mut blocks = self.stack.inner.uses.keys();
        blocks.any(|block| super::users::any_up(&self.stack, block))
            || self.waiting.any(&self.stack)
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

    fn serves_within(&self, wait: Duration) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            let until = Instant::now() + wait;
            loop {
                if self.hidden.serves() {
                    return true;
                }
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                tokio::time::sleep(left.min(LOOK_EVERY)).await;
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
        Box::pin(async {
            self.was_absent.store(false, Ordering::SeqCst);
            self.another();
        })
    }

    fn absent<'a>(&'a self, why: &'a str) -> BoxFuture<'a, ()> {
        self.was_absent.store(true, Ordering::SeqCst);
        Box::pin(self.waiting.absent(&self.stack, why))
    }

    fn say(&self, line: &str) {
        super::hidden::say(line);
    }
}

#[cfg(test)]
#[path = "again_tests.rs"]
mod tests;
