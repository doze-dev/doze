//! The net under all the rules for single files: it knows no names, only times. Whatever an app does with its files, it is not
//! restarted for ever without a pause. After [`ROW`] restarts in a row, each for a change [`SOON`] after the start before, the
//! next one waits for [`PAUSE`]. What changes meanwhile goes into that start, so no save is lost.
//!
//! Somebody who saves without a pause gets into it too, and goes on saving during the wait. So after a change in it that comes
//! later than the start does, the wait is over once nothing was saved for [`PAUSE`]; for longer when that was so in the wait
//! before too, for an app may do it each time. Nobody saves so for ever: after [`MANY`] waits in a row each one is twice as
//! long, to [`LONGEST`]. A change later than [`SOON`] while nothing waits ends the row.

use super::ToWait;
use super::said::{Held, When};
use std::path::PathBuf;
use std::time::Duration;

/// A change that comes no later after a start began, or was over, may be made by the start.
pub(super) const SOON: Duration = Duration::from_secs(2);

/// How many such restarts in a row are made at once.
const ROW: u32 = 10;

const PAUSE: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(60);

/// So many waits in a row are no longer than that: a script may save so evenly for some time.
const MANY: u32 = 16;

#[derive(Debug, Default)]
pub(super) struct Storm {
    /// How many restarts there were in this row, and how many of them waited.
    row: u32,
    waited: u32,
    /// Something changed late in the latest one that waited.
    was_late: bool,
    wait: Option<Wait>,
}

/// The restart that waits.
#[derive(Debug)]
struct Wait {
    held: Held,
    /// The look that ends it, and the one that ends it once nothing changes any more.
    turn: u64,
    quiet: Option<u64>,
    is_over: bool,
}

impl Storm {
    /// How long the next one waits.
    fn pause(&self) -> Duration {
        let longer = (self.waited + 1).saturating_sub(MANY);
        PAUSE.saturating_mul(1 << longer.min(10)).min(LONGEST)
    }

    /// A start begins, which has all that changed until now.
    pub(super) fn starts(&mut self) {
        self.wait = None;
    }

    /// A person asked for it. What waits goes on waiting, for its change is not in a start yet.
    pub(super) fn forgive(&mut self) {
        (self.row, self.waited, self.was_late) = (0, 0, false);
    }

    /// It is to be restarted, for a change that came `late` after the start or not. `None`: at once.
    pub(super) fn restarts(&mut self, late: bool) -> Option<When> {
        if late {
            self.forgive();
            return None;
        }
        if self.row < ROW {
            self.row += 1;
            return None;
        }
        Some(When::InRow(self.row, self.pause()))
    }

    /// The restart for `held` waits, and is looked at in this `turn`.
    pub(super) fn waits_for(&mut self, held: Held, turn: u64) -> ToWait {
        let wait = self.pause();
        let path = held.path.clone();
        self.row += 1;
        self.wait = Some(Wait {
            held,
            turn,
            quiet: None,
            is_over: false,
        });
        (path, Some((wait, turn)))
    }

    pub(super) fn waits(&self) -> bool {
        self.wait.is_some()
    }

    /// Something changed late during the wait. The look that is to be made in this `turn`; the wait may be over before.
    pub(super) fn is_late(&mut self, turn: u64) -> Option<ToWait> {
        let quiet = if self.was_late { self.pause() } else { PAUSE };
        let wait = self.wait.as_mut()?;
        wait.quiet = Some(turn);
        Some((wait.held.path.clone(), Some((quiet, turn))))
    }

    /// The time of the look `turn` has come. Whether the wait is over.
    pub(super) fn is_over(&mut self, turn: u64) -> bool {
        let Some(wait) = &mut self.wait else {
            return false;
        };
        if wait.is_over || wait.turn != turn && wait.quiet != Some(turn) {
            return false;
        }
        wait.is_over = true;
        self.waited += 1;
        self.was_late = wait.quiet.is_some();
        true
    }

    /// The file to restart for, once its wait is over.
    pub(super) fn due(&self) -> Option<PathBuf> {
        let wait = self.wait.as_ref().filter(|w| w.is_over)?;
        Some(wait.held.path.clone())
    }

    pub(super) fn held(&self) -> Option<&Held> {
        self.wait.as_ref().map(|w| &w.held)
    }
}
