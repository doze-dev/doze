//! Whether a command without a terminal has begun (`exec web ls`, an attached `run`). An engine whose machine hangs makes
//! the command and then says nothing for ever, which looks like a command that has nothing to say. So when nothing at all
//! has come for a while, the engine is asked once whether it answers for it. One that does is never asked again: a quiet
//! command costs nothing. One that does not is waited for a while longer, which is said, and then the run ends.

use super::way_out::{Answers, Asked, Size, Way};
use std::time::{Duration, Instant};

/// How long nothing may come before the engine is asked.
const QUIET: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// How long after no answer it is asked again.
const AGAIN: Duration = Duration::from_secs(1);
/// How long an engine that does not answer is waited for, from the first time.
pub(crate) const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 });

enum Stage {
    Quiet(Instant),
    Asked(Asked),
    /// It did not answer, first at the first of these, last at the second.
    Silent(Instant, Instant, Option<Asked>),
    /// Something came, or it answered.
    Begun,
}

pub(crate) struct Begins {
    answers: Answers,
    stage: Stage,
}

impl Begins {
    pub(crate) fn new(answers: Answers) -> Begins {
        Begins {
            answers,
            stage: Stage::Quiet(Instant::now()),
        }
    }

    /// Looks again; `wrote`: something came since the last look.
    pub(crate) fn look(&mut self, wrote: bool, size: Size<'_>) -> Way {
        let was = std::mem::replace(&mut self.stage, Stage::Begun);
        if wrote {
            return match was {
                Stage::Silent(..) => Way::Back,
                _ => Way::Go,
            };
        }
        let ask = || Asked::now(&self.answers, size);
        let (stage, way) = match was {
            Stage::Begun => (Stage::Begun, Way::Go),
            Stage::Quiet(at) if at.elapsed() >= QUIET => (Stage::Asked(ask()), Way::Go),
            Stage::Quiet(at) => (Stage::Quiet(at), Way::Go),
            Stage::Asked(asked) => match asked.heard() {
                None => (Stage::Asked(asked), Way::Go),
                Some(true) => (Stage::Begun, Way::Go),
                Some(false) => {
                    let now = Instant::now();
                    (Stage::Silent(now, now, None), Way::Tell)
                }
            },
            Stage::Silent(first, last, asked) => match (asked.as_ref().map(Asked::heard), asked) {
                (Some(Some(true)), _) => (Stage::Begun, Way::Back),
                _ if first.elapsed() >= PATIENCE => (Stage::Begun, Way::Leave),
                (Some(Some(false)), _) => (Stage::Silent(first, Instant::now(), None), Way::Go),
                (None, _) if last.elapsed() >= AGAIN => {
                    (Stage::Silent(first, last, Some(ask())), Way::Go)
                }
                (_, asked) => (Stage::Silent(first, last, asked), Way::Go),
            },
        };
        self.stage = stage;
        way
    }
}
