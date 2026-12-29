//! Asking the daemon to do something while a person may press Ctrl-C (Go wraps every command in
//! `signal.NotifyContext`): the verb is sent, and its answer waited for in short steps with the interrupt looked at
//! between them, so Ctrl-C or SIGTERM ends the run at once with exit 130 and, under `--json`, its envelope. The daemon
//! finishes what it was asked; only the waiting stops.

use super::image::Image;
use super::told::Told;
use crate::ctx::Ctx;
use crate::output::Mode;
use doze_control::{Connection, Error, Request, Response, Verb};
use doze_os::interrupt::Interrupt;
use std::path::{Path, PathBuf};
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
    /// The doze home, where the daemon of the shared containers is found.
    home: PathBuf,
}

impl Asker {
    /// Takes Ctrl-C over for the rest of the run.
    pub(crate) fn new(conn: Connection, ctx: &Ctx<'_>, mode: &Mode) -> Asker {
        Asker {
            conn,
            interrupt: ctx.host.watch_interrupt(),
            timeout: mode.timeout,
            home: ctx.home.clone(),
        }
    }

    /// One that leaves Ctrl-C alone (it ends the run, as it always does), for a command that later hands Ctrl-C to a
    /// command of its own (`connect`).
    pub(crate) fn unwatched(conn: Connection, home: &Path, mode: &Mode) -> Asker {
        Asker::within(conn, home, mode.timeout)
    }

    /// The same, for a verb that may take `timeout`.
    pub(crate) fn within(conn: Connection, home: &Path, timeout: Duration) -> Asker {
        Asker {
            conn,
            interrupt: Interrupt::never(),
            timeout,
            home: home.to_owned(),
        }
    }

    /// Ctrl-C or SIGTERM came.
    pub(crate) fn raised(&self) -> bool {
        self.interrupt.raised()
    }

    pub(crate) fn interrupt(&self) -> &Interrupt {
        &self.interrupt
    }

    /// Runs `verb` on `target` (empty: the daemon's "all") and waits for it, at most `--timeout` and for as long as an
    /// image that it needs is on its way.
    pub(crate) fn verb(&self, verb: Verb, target: &str) -> Result<(), Stop> {
        self.verb_while(verb, target, &mut |_| {})
    }

    /// [`Asker::verb`], which tells `err` what is waited for once that takes a while.
    pub(crate) fn verb_told(
        &self,
        err: &mut dyn std::io::Write,
        verb: Verb,
        target: &str,
    ) -> Result<(), Stop> {
        let mut told = Told::of(target);
        self.verb_while(verb, target, &mut |at| told.poll(err, at))
    }

    /// [`Asker::verb`] of one that no Ctrl-C ends.
    pub(crate) fn verb_done(&self, verb: Verb, target: &str) -> Result<(), Error> {
        self.verb(verb, target).map_err(|stop| match stop {
            Stop::Failed(e) => e,
            Stop::Interrupted => Error::Closed("interrupted".into()),
        })
    }

    /// [`Asker::verb`], calling `meanwhile` between the steps of the wait (`up`'s progress) with how far that image is.
    pub(crate) fn verb_while(
        &self,
        verb: Verb,
        target: &str,
        meanwhile: &mut dyn FnMut(Option<&str>),
    ) -> Result<(), Stop> {
        let mut image = Image::of(&self.conn, &self.home, target);
        let request = Request::verb(verb, target);
        // What stops something waits for no image.
        let starts = matches!(verb, Verb::Up | Verb::Wake | Verb::Restart | Verb::Task);
        self.waited(request, self.timeout, &mut || {
            let on_its_way = if starts { image.look() } else { None };
            meanwhile(on_its_way);
            image.comes()
        })
        .map(drop)
    }

    /// Sends `req` and waits for its answer, at most `timeout`, calling `meanwhile` between the steps of the wait.
    pub(crate) fn call_while(
        &self,
        req: Request,
        timeout: Duration,
        meanwhile: &mut dyn FnMut(),
    ) -> Result<Response, Stop> {
        self.waited(req, timeout, &mut || {
            meanwhile();
            false
        })
    }

    /// The same, without the time in which `goes_on` says that something is still coming.
    fn waited(
        &self,
        req: Request,
        timeout: Duration,
        goes_on: &mut dyn FnMut() -> bool,
    ) -> Result<Response, Stop> {
        if self.interrupt.raised() {
            return Err(Stop::Interrupted);
        }
        let pending = self.conn.send(req).map_err(Stop::Failed)?;
        let mut left = timeout;
        loop {
            let from = Instant::now();
            if self.interrupt.raised() {
                return Err(Stop::Interrupted);
            }
            if let Some(answer) = pending.poll(STEP) {
                return answer.map_err(Stop::Failed);
            }
            if !goes_on() {
                left = left.saturating_sub(from.elapsed());
            }
            if left.is_zero() {
                return Err(Stop::Failed(Error::Timeout(timeout)));
            }
        }
    }
}

/// Against a daemon, whose control socket Windows does not have yet.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use doze_control::fixture::{FixtureDaemon, Script, temp_socket};
    use doze_control::{InstanceView, PullingView};

    const SAID: &str = "pulling ollama/ollama · 1.2 of 2.5 GB";

    /// `doze up web`, which needs `db`, of a daemon that takes twice as long as is waited for; what was said meanwhile.
    fn up(pulling: Option<PullingView>) -> (Result<(), Stop>, Vec<String>) {
        let one = |name: &str, needs: &[&str]| InstanceView {
            name: name.into(),
            state: "booting".into(),
            needs: needs.iter().map(|n| (*n).to_owned()).collect(),
            ..InstanceView::default()
        };
        let db = InstanceView {
            pulling,
            ..one("db", &[])
        };
        let mut script = Script {
            verb_delay: Duration::from_millis(3600),
            at_once: true,
            ..Script::default()
        };
        script.status.instances = vec![one("web", &["db"]), db];
        let daemon = FixtureDaemon::start(&temp_socket("image"), script).unwrap();
        let ask = Asker {
            conn: daemon.client().dial().unwrap(),
            interrupt: Interrupt::never(),
            timeout: Duration::from_millis(1800),
            home: PathBuf::new(),
        };
        let mut said: Vec<String> = Vec::new();
        let done = ask.verb_while(Verb::Up, "web", &mut |image| {
            said.extend(image.map(str::to_owned));
        });
        said.dedup();
        (done, said)
    }

    #[test]
    fn the_time_an_image_takes_is_not_the_timeouts() {
        let (done, said) = up(Some(PullingView {
            said: SAID.into(),
            ..PullingView::default()
        }));
        done.unwrap();
        assert_eq!(said, [SAID]);
    }

    #[test]
    fn a_start_that_waits_for_nothing_is_given_up_in_its_time() {
        let (done, said) = up(None);
        assert!(matches!(done, Err(Stop::Failed(Error::Timeout(_)))));
        assert!(said.is_empty());
    }
}
