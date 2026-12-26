//! Asking the daemon to do something while a person may press Ctrl-C (Go wraps every command in
//! `signal.NotifyContext`): the verb is sent, and its answer waited for in short steps with the interrupt looked at
//! between them, so Ctrl-C or SIGTERM ends the run at once with exit 130 and, under `--json`, its envelope. The daemon
//! finishes what it was asked; only the waiting stops.

use crate::ctx::Ctx;
use crate::output::Mode;
use doze_control::{Connection, Error, Request, Response, Verb};
use doze_os::interrupt::Interrupt;
use std::time::{Duration, Instant};

/// How often the wait looks at the interrupt.
const STEP: Duration = Duration::from_millis(100);

/// Why a verb did not finish.
#[derive(Debug)]
pub(crate) enum Stop {
    /// Ctrl-C or SIGTERM.
    Interrupted,
    /// The daemon said no, or did not answer in time.
    Failed(Error),
}

/// A connection, the interrupt and how long one verb may take.
#[derive(Debug)]
pub(crate) struct Asker {
    pub(crate) conn: Connection,
    interrupt: Interrupt,
    timeout: Duration,
}

impl Asker {
    /// Takes Ctrl-C over for the rest of the run.
    pub(crate) fn new(conn: Connection, ctx: &Ctx<'_>, mode: &Mode) -> Asker {
        Asker {
            conn,
            interrupt: ctx.host.watch_interrupt(),
            timeout: mode.timeout,
        }
    }

    /// One that leaves Ctrl-C alone (it ends the run, as it always does), for a command that later hands Ctrl-C to a
    /// command of its own (`connect`).
    pub(crate) fn unwatched(conn: Connection, mode: &Mode) -> Asker {
        Asker {
            conn,
            interrupt: Interrupt::never(),
            timeout: mode.timeout,
        }
    }

    /// Ctrl-C or SIGTERM came.
    pub(crate) fn raised(&self) -> bool {
        self.interrupt.raised()
    }

    pub(crate) fn interrupt(&self) -> &Interrupt {
        &self.interrupt
    }

    /// Runs `verb` on `target` (empty: the daemon's "all") and waits for it, at most `--timeout`.
    pub(crate) fn verb(&self, verb: Verb, target: &str) -> Result<(), Stop> {
        self.verb_while(verb, target, &mut || {})
    }

    /// [`Asker::verb`], calling `meanwhile` between the steps of the wait (`up`'s progress).
    pub(crate) fn verb_while(
        &self,
        verb: Verb,
        target: &str,
        meanwhile: &mut dyn FnMut(),
    ) -> Result<(), Stop> {
        self.call_while(Request::verb(verb, target), self.timeout, meanwhile)
            .map(drop)
    }

    /// Sends `req` and waits for its answer, at most `timeout`, calling `meanwhile` between the steps of the wait.
    pub(crate) fn call_while(
        &self,
        req: Request,
        timeout: Duration,
        meanwhile: &mut dyn FnMut(),
    ) -> Result<Response, Stop> {
        if self.interrupt.raised() {
            return Err(Stop::Interrupted);
        }
        let pending = self.conn.send(req).map_err(Stop::Failed)?;
        let deadline = Instant::now() + timeout;
        loop {
            if self.interrupt.raised() {
                return Err(Stop::Interrupted);
            }
            if let Some(answer) = pending.poll(STEP) {
                return answer.map_err(Stop::Failed);
            }
            meanwhile();
            if Instant::now() >= deadline {
                return Err(Stop::Failed(Error::Timeout(timeout)));
            }
        }
    }
}
