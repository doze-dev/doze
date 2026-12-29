//! What a start is at, when that is something of its own that can take long: a `setup` or `on_ready` command, a download,
//! an `env_file` that is a named pipe. Who waits for the start is told it, and since when: one that hangs has a name.

use crate::engine::Engine;
use std::time::SystemTime;

/// One of them, under way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doing {
    /// `running on_ready: bun run migrate`.
    pub said: String,
    pub since: SystemTime,
}

/// Until this is dropped, `name`'s start is at it.
#[derive(Debug)]
pub(crate) struct AtIt<'a> {
    e: &'a Engine,
    name: &'a str,
}

impl Engine {
    /// What the start of `name` is at, while it is.
    #[must_use]
    pub fn doing(&self, name: &str) -> Option<Doing> {
        self.update(|c| c.live.get(name).and_then(|l| l.doing.clone()))
    }

    /// `name`'s start is at `said` now, which may hold what its block keeps secret.
    pub(crate) fn at<'a>(&'a self, name: &'a str, said: String) -> AtIt<'a> {
        self.at_since(name, said, SystemTime::now())
    }

    /// [`Self::at`], for something that began at `since` and is said only now.
    pub(crate) fn at_since<'a>(
        &'a self,
        name: &'a str,
        said: String,
        since: SystemTime,
    ) -> AtIt<'a> {
        let doing = Doing {
            said: self.shown(name).text(said),
            since,
        };
        self.is_at(name, Some(doing));
        AtIt { e: self, name }
    }

    fn is_at(&self, name: &str, doing: Option<Doing>) {
        self.update(|c| c.live.entry(name.to_owned()).or_default().doing = doing);
        self.nudge();
    }
}

impl Drop for AtIt<'_> {
    fn drop(&mut self) {
        self.e.is_at(self.name, None);
    }
}
