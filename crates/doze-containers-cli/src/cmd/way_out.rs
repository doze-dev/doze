//! The way out of a session with a terminal (`exec -it`, `run -it`) whose engine does not answer any more. Every key goes
//! to the container there, Ctrl-C too, so nothing a person types would end a session that goes nowhere.
//!
//! A Ctrl-C after which nothing at all is written for a moment has the engine asked whether it still answers for this
//! session. One that does is left alone, and nothing is said: the program does as it likes with its Ctrl-C. When it does
//! not, that is said, and the next Ctrl-C leaves. Anything written meanwhile ends the doubt, and so does an answer: the engine
//! goes on being asked, and one that was only slow has its session back.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How long after Ctrl-C with nothing written the engine is asked.
const SILENT: Duration = Duration::from_secs(1);
/// How long after no answer it is asked again.
const AGAIN: Duration = Duration::from_secs(1);

/// How the terminal's size is had, when it is needed.
pub(crate) type Size<'a> = &'a dyn Fn() -> Option<(u16, u16)>;

/// Whether the engine answers for the session, given the terminal's size; asked on a thread of its own.
pub(crate) type Answers = Arc<dyn Fn(Option<(u16, u16)>) -> bool + Send + Sync>;

/// Whether `typed` has a Ctrl-C: the byte, or what a terminal sends for it when a program asked for keys in full.
pub(crate) fn ctrl_c(typed: &[u8]) -> bool {
    typed.contains(&3) || typed.windows(7).any(|w| w == b"\x1b[99;5u")
}

/// A question to the engine, on its way.
pub(crate) struct Asked(Receiver<bool>);

impl Asked {
    pub(crate) fn now(answers: &Answers, size: Size<'_>) -> Asked {
        let (tx, rx) = mpsc::channel();
        let (answers, size) = (Arc::clone(answers), size());
        std::thread::spawn(move || {
            let _ = tx.send(answers(size));
        });
        Asked(rx)
    }

    /// Whether the engine answered; `None` while that is not known.
    pub(crate) fn heard(&self) -> Option<bool> {
        match self.0.try_recv() {
            Ok(answered) => Some(answered),
            Err(TryRecvError::Empty) => None,
            // The question itself went wrong: that says nothing against the engine.
            Err(TryRecvError::Disconnected) => Some(true),
        }
    }
}

enum Stage {
    /// Nothing is wrong, as far as is known; when Ctrl-C was pressed, until something is written.
    Fine(Option<Instant>),
    Asked(Asked),
    /// The engine did not answer, and the person was told. It is asked again, after a while.
    Told(Instant, Option<Asked>),
}

/// What to do now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Go,
    /// Say that the engine does not answer and how to leave.
    Tell,
    /// Say that it answers again: Ctrl-C is the program's as before.
    Back,
    Leave,
}

pub(crate) struct WayOut {
    /// A message for each Ctrl-C typed.
    presses: Receiver<()>,
    answers: Answers,
    stage: Stage,
}

impl WayOut {
    pub(crate) fn new(presses: Receiver<()>, answers: Answers) -> WayOut {
        WayOut {
            presses,
            answers,
            stage: Stage::Fine(None),
        }
    }

    /// Looks again; `wrote`: the session wrote something since the last look.
    pub(crate) fn look(&mut self, wrote: bool, size: Size<'_>) -> Way {
        let pressed = self.presses.try_iter().count() > 0;
        if wrote {
            let told = matches!(self.stage, Stage::Told(..));
            self.stage = Stage::Fine(None);
            return if told { Way::Back } else { Way::Go };
        }
        let (next, way) = match std::mem::replace(&mut self.stage, Stage::Fine(None)) {
            Stage::Told(at, asked) => self.told(at, asked, pressed, size),
            Stage::Fine(Some(at)) if at.elapsed() >= SILENT => {
                (Stage::Asked(Asked::now(&self.answers, size)), Way::Go)
            }
            Stage::Fine(at) => {
                let at = at.or_else(|| pressed.then(Instant::now));
                (Stage::Fine(at), Way::Go)
            }
            Stage::Asked(asked) => match asked.heard() {
                None => (Stage::Asked(asked), Way::Go),
                Some(true) => (Stage::Fine(None), Way::Go),
                Some(false) => (Stage::Told(Instant::now(), None), Way::Tell),
            },
        };
        self.stage = next;
        way
    }

    /// After the person was told, last because of what was heard `at`.
    fn told(
        &self,
        at: Instant,
        asked: Option<Asked>,
        pressed: bool,
        size: Size<'_>,
    ) -> (Stage, Way) {
        let heard = asked.as_ref().map(Asked::heard);
        if heard == Some(Some(true)) {
            return (Stage::Fine(None), Way::Back);
        }
        let stage = match heard {
            Some(None) => Stage::Told(at, asked),
            Some(Some(_)) => Stage::Told(Instant::now(), None),
            None if at.elapsed() >= AGAIN => Stage::Told(at, Some(Asked::now(&self.answers, size))),
            None => Stage::Told(at, None),
        };
        (stage, if pressed { Way::Leave } else { Way::Go })
    }
}

#[cfg(test)]
#[path = "way_out_tests.rs"]
mod tests;
