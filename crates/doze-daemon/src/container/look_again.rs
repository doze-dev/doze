//! When a container that the engine did not answer for is looked at again. The engine says what moves, but only on a
//! connection that lives: one that hung for a while and is back says nothing by itself of what a look missed meanwhile.
//! So while the last look at one failed, the next comes after a wait that grows; with all of them known nothing waits
//! and nothing wakes.

use super::truth::Seen;
use super::{ContainerPlanner, Containers};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const FIRST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(30);

/// The next look at those that are not known, if any is not.
#[derive(Debug, Default)]
pub(super) struct Again {
    due: Option<(Instant, Duration)>,
}

/// Those of `all` that the engine did not answer for.
pub(super) fn unknown(all: &Containers) -> Vec<Arc<ContainerPlanner>> {
    let mut all = Vec::clone(&all.now());
    all.retain(|p| p.seen() == Seen::Unknown);
    all
}

impl Again {
    /// Something moved: `any` says whether one is not known.
    pub(super) fn moved(&mut self, any: bool) {
        match (any, self.due) {
            (false, _) => self.due = None,
            (true, None) => self.due = Some((Instant::now() + FIRST, FIRST)),
            (true, Some(_)) => {}
        }
    }

    /// They were looked at again: `any` says whether one is still not known.
    pub(super) fn looked(&mut self, any: bool) {
        let waited = self.due.map_or(FIRST, |(_, wait)| wait);
        let wait = (waited * 2).min(LONGEST);
        self.due = any.then(|| (Instant::now() + wait, wait));
    }

    /// Comes back when the next look is due: never while all are known.
    pub(super) async fn comes(&self) {
        match self.due {
            Some((at, _)) => tokio::time::sleep_until(at).await,
            None => std::future::pending().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_grows_and_ends_when_all_are_known() {
        let wait = |a: &Again| a.due.map(|(_, wait)| wait.as_secs());
        let mut a = Again::default();
        a.moved(false);
        assert_eq!(wait(&a), None);
        a.moved(true);
        let first = a.due;
        // What else moves meanwhile does not put it off.
        a.moved(true);
        assert_eq!(a.due, first);
        let mut waits = Vec::new();
        for _ in 0..6 {
            waits.extend(wait(&a));
            a.looked(true);
        }
        assert_eq!(waits, [2, 4, 8, 16, 30, 30]);
        a.looked(false);
        assert_eq!(wait(&a), None);
        a.moved(true);
        assert_eq!(wait(&a), Some(2));
        a.moved(false);
        assert_eq!(wait(&a), None);
    }
}
