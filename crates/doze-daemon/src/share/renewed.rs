//! What a project does when the data in a shared container is new: it was reset, or its volumes were made again. An app that
//! is awake would go on against an empty database, and nothing would run its tasks. The daemon that runs the container
//! lets no connection through until every project has done this:
//!
//! 1. stop everything of its own that uses it (killed when it does not end in its grace);
//! 2. say so (`share.quiet`), naming the data it stopped for;
//! 3. wake what was awake. That start asks for the container first, so it waits until the others have said so too, and it
//!    runs the tasks before the apps, as their data is new.
//!
//! What cannot be stopped is said, tried again, and never called quiet.

use super::hidden::{Hidden, Left, apart};
use super::moved::Waiting;
use super::users::stop_users;
use super::using::Share;
use crate::Daemon;
use doze_control::InstanceView;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// How often what could not be stopped is tried again.
const AGAIN: Duration = Duration::from_secs(2);

/// Which data everything of this stack that runs was started with; `None` until its first start.
#[derive(Debug)]
pub(super) struct Known(watch::Sender<Option<String>>);

/// The data that is in the container, as the daemon that runs it last said, and whether that waits for this project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct News {
    data: String,
    waits: bool,
}

impl Known {
    pub(super) fn new() -> Known {
        Known(watch::Sender::new(None))
    }

    /// Whether a start may go on with `data`. Not while something runs that was started with other data, which has to be
    /// stopped first.
    pub(super) fn admits(&self, data: &str) -> bool {
        let mut admits = true;
        self.0.send_if_modified(|known| match known {
            None => {
                *known = Some(data.to_owned());
                true
            }
            Some(known) => {
                admits = known == data;
                false
            }
        });
        admits
    }

    /// Told each time it is other data.
    pub(super) fn changes(&self) -> watch::Receiver<Option<String>> {
        self.0.subscribe()
    }

    fn is(&self, data: &str) -> bool {
        self.0.borrow().as_deref() == Some(data)
    }

    fn unknown(&self) -> bool {
        self.0.borrow().is_none()
    }

    fn set(&self, data: &str) {
        self.0.send_replace(Some(data.to_owned()));
    }
}

/// Hands on what the daemon that runs the containers says of the ones this project uses.
pub(super) fn hear<'a>(shares: impl Iterator<Item = &'a Arc<Share>>, said: &[InstanceView]) {
    for share in shares {
        let Some(v) = said.iter().find(|v| v.name == share.name()) else {
            continue;
        };
        let news = News {
            data: v.data.clone(),
            waits: v.waits_for.contains(share.project()),
        };
        if !news.data.is_empty() {
            share
                .news
                // Said again for as long as it is waited for: what this project answered may not have arrived.
                .send_if_modified(|n| (news.waits || *n != news).then(|| *n = news).is_some());
        }
    }
}

/// One shared container: every block of doze.hcl that names it.
type One = Vec<Arc<Share>>;

/// The blocks by the container they name.
pub(super) fn by_name<'a>(shares: impl Iterator<Item = &'a Arc<Share>>) -> Vec<One> {
    let mut all: BTreeMap<&str, One> = BTreeMap::new();
    for share in shares {
        all.entry(share.name()).or_default().push(share.clone());
    }
    all.into_values().collect()
}

/// Does what is new for the container `one`, for as long as this stack's daemon runs. It listens from this call on, not
/// from when the task first runs: news that came in between would count as seen, and it is said once.
pub(super) fn keep_up(
    d: Daemon,
    one: One,
    waiting: Arc<Waiting>,
) -> impl Future<Output = ()> + Send + 'static {
    let news = one.first().map(|first| first.news.subscribe());
    async move {
        if let Some(news) = news {
            follow(d, one, waiting, news).await;
        }
    }
}

async fn follow(d: Daemon, one: One, waiting: Arc<Waiting>, mut news: watch::Receiver<News>) {
    let mut said = String::new();
    // The data that was said to be new last.
    let mut heard = String::new();
    while news.changed().await.is_ok() {
        loop {
            let now = news.borrow_and_update().clone();
            match renew(&d, &one, &waiting, &now, &mut heard).await {
                Ok(()) => break,
                Err(why) if why == said => {}
                Err(why) => {
                    super::hidden::say(&why);
                    said = why;
                }
            }
            tokio::time::sleep(AGAIN).await;
        }
    }
}

/// The project is waited for as a whole, so it is quiet once the users of every block of `one` are. Until that is said the
/// data counts as unknown here, so what failed is done again as a whole, and nothing starts on it. `heard` is the data that
/// was said to be new last.
async fn renew(
    d: &Daemon,
    one: &One,
    waiting: &Waiting,
    now: &News,
    heard: &mut String,
) -> Result<(), String> {
    let Some(first) = one.first() else {
        return Ok(());
    };
    let other = |s: &&Arc<Share>| !s.known.is(&now.data) && !s.known.unknown();
    let renewed: Vec<_> = one.iter().filter(other).collect();
    let mut again = Vec::new();
    for share in &renewed {
        let (stopped, failed) = match stop_users(d, share.block()).await {
            Ok(stopped) => (stopped, None),
            Err((stopped, why)) => (stopped, Some(why)),
        };
        again.extend(stopped.iter().cloned());
        waiting.keep(share.block(), stopped);
        if let Some(why) = failed {
            return Err(format!(
                "the data in the shared {} is new, but {why}, so it still waits for this project",
                first.name()
            ));
        }
    }
    if !renewed.is_empty() && *heard != now.data {
        heard.clone_from(&now.data);
        let who = match again.as_slice() {
            [] => String::new(),
            all => format!(": {} is started again, tasks first", all.join(", ")),
        };
        super::hidden::say(&format!(
            "the data in the shared {} is new{who}",
            first.name()
        ));
    }
    if now.waits || !renewed.is_empty() {
        quiet(&first.hidden, first, &now.data).await?;
    }
    for share in one {
        share.known.set(&now.data);
    }
    for share in renewed {
        waiting.wake(d, share.block());
    }
    Ok(())
}

/// Says that nothing of this project from before `data` runs. When the daemon it is said to is gone or leaves, the next one
/// asks. One that is there and could not be told goes on waiting, and does not ask again by itself: that is an error.
async fn quiet(hidden: &Hidden, share: &Share, data: &str) -> Result<(), String> {
    let (hidden, project) = (hidden.clone(), share.project().clone());
    let (name, data) = (share.name().to_owned(), data.to_owned());
    apart(move || {
        let (why, answered) = match hidden.there() {
            Err(why) => (why, false),
            Ok(c) => match c.share_quiet(project, &name, &data) {
                Ok(_) => return Ok(()),
                Err(e) if super::hidden::leaving(&e) => return Ok(()),
                Err(e) => (e.to_string(), !super::hidden::gone(&e)),
            },
        };
        if !answered && hidden.left() != Left::Running {
            return Ok(());
        }
        Err(format!(
            "the shared {name} was not told that this project is stopped: {why}"
        ))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_goes_on_with_the_data_that_what_runs_has() {
        let known = Known::new();
        assert!(known.admits("one"), "nothing ran before");
        assert!(known.admits("one"));
        assert!(!known.admits("two"), "what runs has the old one");
        known.set("two");
        assert!(known.admits("two"));
        assert!(!known.admits("one"), "an answer from before");
    }
}
