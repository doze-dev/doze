//! The apps that were stopped until a shared container is back, each on the list until one of these:
//!
//! | It | Then |
//! |----|------|
//! | ran, whoever started it | off the list: whether it is awake later is its own matter |
//! | was turned off, or put to sleep by a person | off the list |
//! | fails to start, and what it uses is there | off the list, and said: the failure is its own |
//! | cannot be started before somebody changes something: another address, other settings, a shared container that a person turned off | off the list, and said |
//! | fails for want of a shared container, or as one daemon follows another | tried again: at once when that daemon is another one, else after a pause that grows to [`RARELY`] |
//!
//! It may use several shared containers, and be started only when all are there. So a try first asks where each is, which
//! wakes nothing and starts no daemon; then the one that was missing last must be ready; and only then is the app started.
//! For one that can never start, a try so wakes nothing but that one.

use super::moved::{AGAIN, AT_MOST};
use super::using::{Refused, Share};
use crate::Daemon;
use doze_engine::{Cause, Error, State};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// The longest pause before a start that failed is tried again: each may start the container, and fail as the last did.
const RARELY: Duration = Duration::from_secs(5 * 60);

/// The list, by the name of the app.
#[derive(Debug, Default)]
pub(super) struct BroughtBack {
    list: Mutex<List>,
    /// Raised when what failed may work now.
    at_once: watch::Sender<()>,
}

#[derive(Debug, Default)]
struct List {
    /// Counts the stops and the tasks.
    count: u64,
    apps: BTreeMap<String, Stopped>,
    /// When a person last put each to sleep, in that count, and when all.
    slept: BTreeMap<String, u64>,
    all_slept: u64,
}

#[derive(Debug)]
struct Stopped {
    /// Which stop it was: one that was stopped again meanwhile is still to be started.
    stop: u64,
    /// How often it was ready by then.
    ready: u64,
    /// Which task starts it.
    task: Option<Task>,
}

#[derive(Debug)]
struct Task {
    id: u64,
    runs: JoinHandle<()>,
}

impl List {
    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// What is on it still waits.
    fn look(&mut self, d: &Daemon) {
        let e = d.engine();
        self.apps.retain(|name, s| {
            e.times_ready(name) == s.ready && e.get(name).is_some_and(|i| !i.off)
        });
    }
}

impl BroughtBack {
    /// Now, for [`BroughtBack::keep`].
    pub(super) fn moment(&self) -> u64 {
        crate::lock(&self.list).next()
    }

    /// Puts on the list what was stopped since the moment `since`: those that a person did not put to sleep meanwhile.
    pub(super) fn keep(&self, d: &Daemon, since: u64, stopped: Vec<String>) -> Vec<String> {
        let mut list = crate::lock(&self.list);
        let slept = |list: &List, name: &str| {
            let one = list.slept.get(name).copied().unwrap_or_default();
            one.max(list.all_slept) > since
        };
        let mut kept = Vec::new();
        for name in stopped {
            if slept(&list, &name) {
                continue;
            }
            let (stop, ready) = (list.next(), d.engine().times_ready(&name));
            let task = list.apps.remove(&name).and_then(|s| s.task);
            list.apps
                .insert(name.clone(), Stopped { stop, ready, task });
            kept.push(name);
        }
        kept
    }

    /// A person puts `name` to sleep, or all when it is empty: off the list, and nothing here starts it any more once this
    /// is back. A start that the engine has begun is the engine's to stop.
    pub(super) async fn put_to_sleep(&self, name: &str) {
        let dropped: Vec<Stopped> = {
            let mut list = crate::lock(&self.list);
            let now = list.next();
            if name.is_empty() {
                list.all_slept = now;
                std::mem::take(&mut list.apps).into_values().collect()
            } else {
                list.slept.insert(name.to_owned(), now);
                list.apps.remove(name).into_iter().collect()
            }
        };
        for task in dropped.into_iter().filter_map(|s| s.task) {
            task.runs.abort();
            let _ = task.runs.await;
        }
    }

    /// Whether anything waits.
    pub(super) fn any(&self, d: &Daemon) -> bool {
        let mut list = crate::lock(&self.list);
        list.look(d);
        !list.apps.is_empty()
    }

    /// What uses `block` waits no more. Those that did.
    pub(super) fn forget(&self, d: &Daemon, block: &str) -> Vec<String> {
        let users = d.engine().stack().users_of(block);
        let mut list = crate::lock(&self.list);
        list.look(d);
        let waited = |name: &String| list.apps.remove(name).is_some();
        users.into_iter().filter(waited).collect()
    }

    /// What failed is tried again now, and not after its pause.
    pub(super) fn at_once(&self) {
        self.at_once.send_replace(());
    }

    /// Starts each that uses `block` and that nothing starts yet, without waiting for it.
    pub(super) fn start(self: &Arc<Self>, d: &Daemon, block: &str) {
        let users = d.engine().stack().users_of(block);
        let mut list = crate::lock(&self.list);
        list.look(d);
        for name in users {
            let task = list.next();
            let Some(s) = list.apps.get_mut(&name).filter(|s| s.task.is_none()) else {
                continue;
            };
            let one = One {
                all: self.clone(),
                d: d.clone(),
                name,
                task,
                missing: block.to_owned(),
            };
            // It looks at the list first, which this holds until it is on it.
            let runs = doze_os::task::spawn(one.start(self.at_once.subscribe()));
            s.task = Some(Task { id: task, runs });
        }
    }

    /// The stop after which `name` still waits, for the one task that starts it.
    fn waits(&self, d: &Daemon, name: &str, task: u64) -> Option<u64> {
        let mut list = crate::lock(&self.list);
        list.look(d);
        let s = list.apps.get(name)?;
        (s.task.as_ref()?.id == task).then_some(s.stop)
    }

    /// `name` waits no more, unless it was stopped again since `stop`.
    fn over(&self, name: &str, stop: u64) {
        let mut list = crate::lock(&self.list);
        if list.apps.get(name).is_some_and(|s| s.stop == stop) {
            list.apps.remove(name);
        }
    }
}

/// The start of one of them.
struct One {
    all: Arc<BroughtBack>,
    d: Daemon,
    name: String,
    task: u64,
    /// The block that was not there last.
    missing: String,
}

/// Why it does not run yet.
struct Not {
    why: String,
    /// Nothing is said of what is said elsewhere.
    quiet: bool,
    /// How long until the next try at most; `None`: there is none.
    again: Option<Duration>,
}

impl From<Refused> for Not {
    fn from(why: Refused) -> Not {
        Not {
            why: why.said().to_owned(),
            quiet: matches!(why, Refused::Unreached(_)),
            again: match why {
                Refused::Lasting(_) => None,
                Refused::NotYet(_) => Some(AT_MOST),
                _ => Some(RARELY),
            },
        }
    }
}

impl One {
    async fn start(mut self, mut at_once: watch::Receiver<()>) {
        let mut wait = AGAIN;
        let mut said = String::new();
        while let Some(stop) = self.all.waits(&self.d, &self.name, self.task) {
            at_once.mark_unchanged();
            let not = match self.tried().await {
                Ok(()) => {
                    let (block, name) = (&self.missing, &self.name);
                    super::hidden::say(&format!("{block} is there again, and {name} runs again"));
                    self.all.over(name, stop);
                    continue;
                }
                Err(not) => not,
            };
            // It was stopped in the middle of it, for want of a container once more. That was said then.
            if self.all.waits(&self.d, &self.name, self.task) != Some(stop) {
                continue;
            }
            // Whatever it says: a start that began under one daemon and ended under the next was no fair try.
            let changed = at_once.has_changed().unwrap_or(false);
            let most = not.again.or(changed.then_some(RARELY));
            if !not.quiet && said != not.why {
                let then = match most {
                    Some(_) => "is tried again",
                    None => "stays stopped",
                };
                super::hidden::say(&format!("{}: {}. It {then}", self.name, not.why));
                said = not.why;
            }
            let Some(most) = most else {
                self.all.over(&self.name, stop);
                continue;
            };
            tokio::select! {
                () = tokio::time::sleep(wait.min(most)) => wait = (wait * 2).min(RARELY),
                Ok(()) = at_once.changed() => wait = AGAIN,
            }
        }
    }

    async fn tried(&mut self) -> Result<(), Not> {
        let needs = self.d.engine().stack().leans_on(&self.name);
        self.there(&needs).await?;
        let missing = needs.iter().find(|n| **n == self.missing);
        if let Some(share) = missing.and_then(|n| self.d.inner.uses.get(n)) {
            share.had_ready().await?;
        }
        // What it needs may have failed for the same want, and is refused to it for a while then, or until a person asks.
        let failed = |n: &&String| {
            let i = self.d.engine().get(n);
            i.is_some_and(|i| i.state == State::Failed)
        };
        for name in needs.iter().filter(failed).chain([&self.name]) {
            // All that was asked takes time: it may have run by now, or been turned off.
            if self.all.waits(&self.d, &self.name, self.task).is_none() {
                return Err(Not {
                    why: String::new(),
                    quiet: true,
                    again: None,
                });
            }
            let Err(why) = self.d.engine().wake(name, Cause::Command).await else {
                continue;
            };
            return Err(match why {
                Error::Outside(w) => {
                    self.missing = w.need;
                    Not {
                        why: w.why,
                        quiet: false,
                        again: (!w.lasts).then_some(RARELY),
                    }
                }
                Error::ShuttingDown(_) => Not {
                    quiet: true,
                    ..not(&why, None)
                },
                Error::Off(_) => not(&why, None),
                // Its own failure, unless what it uses went while it started.
                why => not(&why, self.there(&needs).await.err().map(|_| RARELY)),
            });
        }
        Ok(())
    }

    /// Every shared container among `needs` is where it was.
    async fn there(&self, needs: &[String]) -> Result<(), Not> {
        let uses = &self.d.inner.uses;
        for share in needs.iter().filter_map(|n| uses.get(n)) {
            if !Share::still(share).await? {
                return Err(Refused::Lasting(share.moved()).into());
            }
        }
        Ok(())
    }
}

fn not(why: &Error, again: Option<Duration>) -> Not {
    Not {
        why: why.to_string(),
        quiet: false,
        again,
    }
}

#[cfg(all(test, unix))]
#[path = "brought_back_tests.rs"]
mod tests;
