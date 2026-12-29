//! Which changes of a watched file are followed: each, unless it is proven that the program makes them. That it writes the
//! file now and then and closes it again shows in nothing but the time, and a time alone says little: a person who saves
//! often hits the same moment too. So doze tries it out.
//!
//! A change that comes as long after the start as the ones after the starts before it is a reason to wait a little before the
//! next restart, another time after each start ([`WAITS`]). What the program does moves along with the starts. A person's
//! next save does not, however evenly they save: it comes at another moment of the start, and is followed at once. A change
//! that came at its moment after [`PROVEN`] starts in a row, over all of these waits, is the program's, and is left out.
//!
//! - Only the starts for that file count, for the waits before others say nothing of it.
//! - No wait is longer because the file changes meanwhile, and a change of another file ends it.
//! - The later changes after the same start are the program's when they come in step with the first, or came so after the last
//!   few starts too. One that comes at no such moment is followed.
//! - Somebody who saves without a pause hits every moment. The waits show that too: the file changed during them. Such a
//!   file is not left out for good, but followed once it was left alone for [`QUIET`].
//! - A file that restarts the app after each of many starts at no moment of its own slows it down by [`SLOWER`], no more.

use super::said::When;
use std::time::{Duration, Instant};

/// How long the restarts wait for which a change came at the same moment as after two starts before, in their turn. Each is
/// another moment by more than [`CLOSE`], and none is a multiple of another.
const WAITS: [Duration; 3] = [
    Duration::from_millis(1_500),
    Duration::from_millis(2_200),
    Duration::from_millis(3_000),
];

/// How many starts in a row a file is followed at once after, though it changed at the same moment.
const AT_ONCE: usize = 2;

/// After how many starts in a row a change has to come at its moment to be the program's.
const PROVEN: usize = AT_ONCE + WAITS.len() + 1;

/// The same of the later changes after a start whose first change is the program's.
const PROVEN_LATER: usize = 3;

/// The most changes after one start whose moments are kept.
const KEPT: usize = 16;

/// The most that two changes at the same moment are apart.
const CLOSE: Duration = Duration::from_millis(200);

/// A start that goes on for so long after the moment without a change is not one more in a row.
const MISSED: Duration = Duration::from_secs(2);

/// How long a file that changes all the time has to be left alone.
const QUIET: Duration = Duration::from_secs(10);

/// After how many starts in a row that a file was the reason of it is said, and by how much each is put off then.
const MANY: usize = 30;
const SLOWER: Duration = Duration::from_secs(2);

/// A change later than this after a start was over is not one more in a row.
const SOON: Duration = Duration::from_secs(30);

/// How long after a start a change came: after it began, and after it was over.
#[derive(Debug, Clone, Copy)]
pub(super) struct After {
    pub(super) began: Duration,
    pub(super) over: Duration,
}

/// Changes that came at the same moment after the starts in a row.
#[derive(Debug, Clone, Copy)]
struct Row {
    /// How long after the first of these starts it came, so that small steps do not add up.
    after: Duration,
    /// After how many.
    times: usize,
}

impl Row {
    fn new(after: Duration) -> Row {
        Row { after, times: 1 }
    }

    /// The same after the next start, which `counts` or does not.
    fn and(&mut self, after: Duration, counts: bool) {
        if self.after.abs_diff(after) <= CLOSE {
            self.times += usize::from(counts);
        } else {
            *self = Row::new(after);
        }
    }
}

/// The changes at one place in the order after a start. A program does something so long after its beginning, or after the end of
/// its start; that is one of them each time, for with starts that take ever other times either may hit by chance.
#[derive(Debug, Clone, Copy)]
struct Moment {
    began: Row,
    /// `None`: it came in the start itself, which says no more than that.
    over: Option<Row>,
}

impl Moment {
    fn new(after: After) -> Moment {
        Moment {
            began: Row::new(after.began),
            over: (!after.over.is_zero()).then(|| Row::new(after.over)),
        }
    }

    fn and(&mut self, after: After, counts: bool) {
        self.began.and(after.began, counts);
        let new = Moment::new(after).over;
        self.over = match (self.over, new) {
            (Some(mut row), Some(_)) => {
                row.and(after.over, counts);
                Some(row)
            }
            (_, new) => new,
        };
    }

    /// After how many starts in a row. Starts that take ever other times hit the same moment after their end by chance more
    /// often, so that takes one more.
    fn times(&self) -> usize {
        let over = self.over.map_or(0, |o| o.times.saturating_sub(1));
        self.began.times.max(over)
    }
}

#[derive(Debug, Default)]
pub(super) struct Moments {
    of: Vec<Moment>,
    /// How many changes came since the start, when the last did, and how long after the one before it.
    seen: usize,
    last: Option<Instant>,
    gap: Option<Duration>,
    /// The last came in the start itself.
    in_start: bool,
    /// It changed while a restart for it waited, since the row began.
    all_the_time: bool,
    /// The latest start was for this file, and not for another.
    for_this: bool,
    /// How many restarts in a row it was the reason of.
    restarts: usize,
}

impl Moments {
    /// Another start begins, so long after the one before.
    pub(super) fn starts(&mut self, since: Duration) {
        let missed = |first: &Moment| since > first.began.after + MISSED;
        if self.seen == 0 {
            (self.restarts, self.for_this) = (0, false);
            if self.of.first().is_some_and(missed) {
                self.of.clear();
            }
        }
        (self.seen, self.last, self.gap) = (0, None, None);
    }

    /// It is restarted now, for this file or for another.
    pub(super) fn restarted(&mut self, for_this: bool) {
        self.for_this = for_this;
    }

    /// What came before says nothing of what comes.
    pub(super) fn forgive(&mut self) {
        *self = Moments::default();
    }

    /// It changed so long `after` the start while a restart for it waited. Whether that goes on waiting: a change at another moment
    /// than those in the waits before is somebody else's.
    pub(super) fn meanwhile(&mut self, at: Instant, after: After) -> bool {
        self.all_the_time = true;
        // Of those in the start only the first was seen, so how this one follows on it is not known.
        let was_in_start = std::mem::replace(&mut self.in_start, after.over.is_zero());
        let in_step = self.steps(at);
        let known = self.seen < self.of.len();
        let goes_on = was_in_start || self.note(after) > 1 || !known || in_step;
        if !goes_on {
            self.of.clear();
        }
        goes_on
    }

    /// Whether the latest change came at a moment of its own.
    pub(super) fn is_new(&self) -> bool {
        self.of.first().is_none_or(|m| m.times() == 1)
    }

    /// A change `at` this time, so long `after` the start. `None`: it is followed.
    pub(super) fn change(&mut self, at: Instant, after: After) -> Option<When> {
        let was_in_start = std::mem::replace(&mut self.in_start, after.over.is_zero());
        let in_step = self.steps(at) || was_in_start && self.seen > 0 && self.all_the_time;
        let times = self.note(after);
        let first = self.of.first().map_or(0, Moment::times);
        if self.seen == 1 && (AT_ONCE + 1..PROVEN).contains(&times) {
            let wait = WAITS.get(times - AT_ONCE - 1);
            return wait.copied().map(When::In);
        }
        if first >= PROVEN {
            let its_own = self.seen == 1 || times >= PROVEN_LATER || in_step;
            if its_own && self.all_the_time {
                return Some(When::Quiet(QUIET));
            }
            if its_own {
                return Some(When::Never);
            }
        }
        self.restarts = if after.over < SOON {
            self.restarts + 1
        } else {
            0
        };
        (self.restarts > MANY).then_some(When::In(SLOWER))
    }

    /// Notes a change; after how many starts in a row it came at this moment.
    fn note(&mut self, after: After) -> usize {
        let place = self.seen;
        self.seen += 1;
        if let Some(m) = self.of.get_mut(place) {
            // Only a start that waited for this file shows whether it moved along.
            m.and(after, place > 0 || self.for_this);
            let times = m.times();
            if times > 1 {
                return times;
            }
            self.of.truncate(place);
        }
        if place == 0 {
            self.all_the_time = false;
        }
        if place == self.of.len() && place < KEPT {
            self.of.push(Moment::new(after));
        }
        1
    }

    /// Notes that a change came at `at`. Whether that was as long after the one before it as that came after the one before, or
    /// as the first after the start: a program that writes every so often. One that writes all the time is not seen each time, so
    /// there it may be several times as long.
    fn steps(&mut self, at: Instant) -> bool {
        let gap = self.last.map(|last| at.saturating_duration_since(last));
        let before = std::mem::replace(&mut self.gap, gap);
        self.last = Some(at);
        let first = self.of.first();
        let over = first.and_then(|m| m.over);
        let steps = [before, first.map(|m| m.began.after), over.map(|o| o.after)];
        let often = self.all_the_time;
        let is_some_of = |gap: Duration, step: Duration| {
            let times = (gap.as_secs_f64() / step.as_secs_f64()).round();
            (times == 1.0 || times > 1.0 && often) && gap.abs_diff(step.mul_f64(times)) <= CLOSE
        };
        let mut steps = steps.into_iter().flatten().filter(|s| *s >= CLOSE * 2);
        gap.is_some_and(|gap| steps.any(|step| is_some_of(gap, step)))
    }
}
