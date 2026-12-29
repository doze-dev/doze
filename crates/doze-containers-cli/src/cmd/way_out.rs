//! The way out of a session with a terminal (`exec -it`, `run -it`) whose engine does not answer any more. Every key goes
//! to the container there, Ctrl-C too, so nothing a person types would end a session that goes nowhere.
//!
//! A Ctrl-C after which nothing at all is written for a moment has the engine asked whether it still answers for this
//! session. One that does is left alone, and nothing is said: the program does as it likes with its Ctrl-C. When it does
//! not, that is said, and the next Ctrl-C leaves. Anything written meanwhile ends the doubt.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How long after Ctrl-C with nothing written the engine is asked.
const SILENT: Duration = Duration::from_secs(1);

/// Whether the engine answers for the session, given the terminal's size; asked on a thread of its own.
pub(crate) type Answers = Arc<dyn Fn(Option<(u16, u16)>) -> bool + Send + Sync>;

/// Whether `typed` has a Ctrl-C: the byte, or what a terminal sends for it when a program asked for keys in full.
pub(crate) fn ctrl_c(typed: &[u8]) -> bool {
    typed.contains(&3) || typed.windows(7).any(|w| w == b"\x1b[99;5u")
}

enum Stage {
    /// Nothing is wrong, as far as is known; when Ctrl-C was pressed, until something is written.
    Fine(Option<Instant>),
    Asked(Receiver<bool>),
    /// The engine did not answer, and the person was told.
    Told,
}

/// What to do now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Go,
    /// Say that the engine does not answer and how to leave.
    Tell,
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
    pub(crate) fn look(&mut self, wrote: bool, size: Option<(u16, u16)>) -> Way {
        let pressed = self.presses.try_iter().count() > 0;
        if wrote {
            self.stage = Stage::Fine(None);
            return Way::Go;
        }
        let (next, way) = match std::mem::replace(&mut self.stage, Stage::Fine(None)) {
            Stage::Told if pressed => (Stage::Told, Way::Leave),
            Stage::Told => (Stage::Told, Way::Go),
            Stage::Fine(Some(at)) if at.elapsed() >= SILENT => (self.ask(size), Way::Go),
            Stage::Fine(at) => {
                let at = at.or_else(|| pressed.then(Instant::now));
                (Stage::Fine(at), Way::Go)
            }
            Stage::Asked(answer) => match answer.try_recv() {
                Ok(false) => (Stage::Told, Way::Tell),
                Err(TryRecvError::Empty) => (Stage::Asked(answer), Way::Go),
                Ok(true) | Err(TryRecvError::Disconnected) => (Stage::Fine(None), Way::Go),
            },
        };
        self.stage = next;
        way
    }

    fn ask(&self, size: Option<(u16, u16)>) -> Stage {
        let (tx, rx) = mpsc::channel();
        let answers = Arc::clone(&self.answers);
        std::thread::spawn(move || {
            let _ = tx.send(answers(size));
        });
        Stage::Asked(rx)
    }
}

#[cfg(test)]
#[path = "way_out_tests.rs"]
mod tests;
