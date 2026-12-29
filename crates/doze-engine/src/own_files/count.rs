//! Which changes of an `env_file` are followed. It is saved so seldom that each change of its variables may be the program's
//! own, whenever it comes: they are counted. The count starts anew when the file was left alone for [`ALONE`], and when a
//! person saved a watched file.
//!
//! The first [`FOLLOWED`] are followed at once. After them the file is held: it restarts the app once it was left alone for a
//! while, longer each time ([`QUIET`]). After the last of these waits a change is only left out when it came as long after
//! the start as the changes after the starts before it: that is a program, for the waits put a person's saves out of step.
//! So the last save of a person whose saves were taken for a program's is applied too.

use super::{Print, said::When};
use std::time::{Duration, Instant};

/// A file that nobody changed for this long, counted from the end of the start, has no changes in a row any more.
const ALONE: Duration = Duration::from_secs(120);

/// How many changes in a row are followed at once.
const FOLLOWED: usize = 3;

/// How long the file has to be left alone before the ones after that are followed, each in its turn, and the last wait for all
/// that come then.
const QUIET: [Duration; 3] = [Duration::from_secs(10), Duration::from_secs(60), ALONE];

/// How many starts before this one have to have had a change as late as this one's for it to be left out. As many as come
/// before the last wait is over, so that a person's saves hardly ever do it by chance.
const ALIKE: usize = 6;

/// The most changes after one start that are looked at so: nobody can say that of more.
const KEPT: usize = 16;

/// Whether two changes came as long after their starts, in the end: no program takes exactly the same time twice.
fn are_alike(a: Duration, b: Duration) -> bool {
    a.abs_diff(b) <= Duration::from_secs(4) + a.max(b) / 10
}

#[derive(Debug, Default)]
pub(super) struct Count {
    /// When it changed last.
    at: Option<Instant>,
    /// How many changes in a row were followed at once.
    followed: usize,
    /// How many of those after them were, once the file was left alone.
    waited: usize,
    /// How long after the end of each of the last starts it changed, each change of it; the latest start is last. One with no
    /// change is not among those before it.
    late: Vec<Vec<Duration>>,
    /// What the latest change since the start had in it: seen again it is no other one. And whether that one was left out as
    /// a program's own.
    seen: Print,
    left_out: bool,
}

impl Count {
    /// A start begins: it reads the file.
    pub(super) fn starts(&mut self) {
        self.read();
        if self.late.last().is_some_and(|last| !last.is_empty()) {
            self.late.push(Vec::new());
            let gone = self.late.len().saturating_sub(ALIKE + 1);
            self.late.drain(..gone);
        }
    }

    /// The program that runs has it as it is.
    pub(super) fn read(&mut self) {
        (self.seen, self.left_out) = (None, false);
    }

    /// What came before says nothing of what comes.
    pub(super) fn forgive(&mut self) {
        (self.followed, self.waited) = (0, 0);
        self.late.clear();
    }

    /// The wait for it is over, and it is followed.
    pub(super) fn waited(&mut self) {
        self.waited += 1;
    }

    /// A change `at` this time, after a start that was `over` then, of a file that has `seen` in it now. `None`: it is
    /// followed.
    pub(super) fn change(
        &mut self,
        at: Instant,
        over: Option<Instant>,
        seen: Print,
    ) -> Option<When> {
        let last = over.map(|over| self.at.map_or(over, |last| last.max(over)));
        if last.is_some_and(|last| at.saturating_duration_since(last) >= ALONE) {
            self.forgive();
        }
        self.at = Some(at);
        let another = seen.is_none() || self.seen != seen;
        self.seen = seen;
        if another {
            let after = over.map_or(Duration::ZERO, |over| at.saturating_duration_since(over));
            self.left_out = self.is_as_before(after);
        }
        if self.followed < FOLLOWED {
            self.followed += 1;
            return None;
        }
        Some(match QUIET.get(self.waited) {
            Some(quiet) => When::Quiet(*quiet),
            None if self.left_out => When::Never,
            None => When::Quiet(ALONE),
        })
    }

    /// Notes a change, this long after the end of the start. Whether each of the starts before it had the same changes so far,
    /// as long after them.
    fn is_as_before(&mut self, after: Duration) -> bool {
        if self.late.is_empty() {
            self.late.push(Vec::new());
        }
        let Some((this, before)) = self.late.split_last_mut() else {
            return false;
        };
        if this.len() == KEPT {
            return false;
        }
        this.push(after);
        let same = |old: &Vec<Duration>| {
            let mut pairs = old.iter().zip(this.iter());
            old.len() >= this.len() && pairs.all(|(a, b)| are_alike(*a, *b))
        };
        before.len() == ALIKE && before.iter().all(same)
    }
}
