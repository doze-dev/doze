//! A command that a `doze down` crosses: both were typed at once, or the stop began while the command waited. The stop has won,
//! and nothing is started again behind it. What the command saw of that, a start that was refused or a connection that was cut,
//! is said as what it is, with the way back. `doze up` says it in its own words (`up.rs`).
//!
//! | The daemon                                                  | What is said                 |
//! |-------------------------------------------------------------|------------------------------|
//! | was asked to stop since the command began                   | the project is being stopped |
//! | is gone, and took its pid file with it, or was asked before | the same                     |
//! | is gone, and left its pid file: it crashed or was killed    | what the command saw         |
//! | was stopping before the command began                       | what the command saw         |
//! | runs                                                        | what the command saw         |

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Mode, Outcome};
use crate::stack::Stack;
use doze_daemon::{LockHolder, stopping};
use doze_projects::StackKey;
use std::time::{Duration, Instant};

/// How long a daemon that hung up is given to be gone.
const ENDS_WITHIN: Duration = Duration::from_secs(5);
const LOOKS: Duration = Duration::from_millis(50);

/// Runs `command`, and says it in plain words when a stop of the project crossed it.
pub(crate) fn by_a_stop(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    command: impl FnOnce(&mut Ctx<'_>) -> Outcome,
) -> Outcome {
    // Without a project there is nothing to cross, and the command says that.
    let before = Stack::find(ctx, mode).ok().map(|s| Before::of(&s.key));
    let done = command(ctx);
    let Some(before) = before else { return done };
    match done {
        Err(d) => Err(before.said(d)),
        Ok(mut done) => {
            done.problem = done.problem.map(|d| before.said(d));
            Ok(done)
        }
    }
}

/// The daemon as it was when a command began.
#[derive(Debug)]
pub(crate) struct Before {
    key: StackKey,
    /// It ran, and nobody had asked it to stop.
    ran: Option<u32>,
    /// It was stopping already.
    stopping: Option<u32>,
}

impl Before {
    pub(crate) fn of(key: &StackKey) -> Before {
        let pid = super::down::identify(key);
        let stops = pid.is_some_and(|pid| stopping::is_asked(key.dir(), pid));
        Before {
            key: key.clone(),
            ran: pid.filter(|_| !stops),
            stopping: pid.filter(|_| stops),
        }
    }

    /// Whether the daemon that ran then was stopped since.
    pub(crate) fn was_stopped(&self) -> bool {
        self.ran.is_some() && self.is_stopped(false)
    }

    /// Whether the project's daemon is being stopped by now, or ended because it was. `talked`: it ran a moment ago, whether
    /// this command found it or started it.
    fn is_stopped(&self, talked: bool) -> bool {
        // In this order: a daemon takes its pid file with it before it lets go of its lock.
        if doze_daemon::lock_holder(self.key.dir()) == LockHolder::Nobody {
            let asked = |pid| stopping::was_asked(self.key.dir(), pid);
            let in_order = !self.key.pid_file().exists() && (talked || self.ran.is_some());
            return in_order || self.ran.is_some_and(asked);
        }
        match super::down::identify(&self.key) {
            Some(pid) if stopping::is_asked(self.key.dir(), pid) => self.stopping != Some(pid),
            // Somebody has started the project again meanwhile.
            Some(pid) => self.ran.is_some_and(|ran| ran != pid),
            None => false,
        }
    }

    /// The same of a daemon that hung up, which may take a moment to end.
    fn hung_up_to_stop(&self) -> bool {
        let from = Instant::now();
        loop {
            if self.is_stopped(true) {
                return true;
            }
            let gone = doze_daemon::lock_holder(self.key.dir()) == LockHolder::Nobody;
            if gone || from.elapsed() > ENDS_WITHIN {
                return self.is_stopped(true);
            }
            std::thread::sleep(LOOKS);
        }
    }

    /// `d`, or that the project is being stopped. What else went wrong is told too: it may have its own reason.
    fn said(&self, d: Diagnostic) -> Diagnostic {
        let crossed = match d.id {
            ids::DAEMON_UNREADABLE => self.hung_up_to_stop(),
            ids::DAEMON_REFUSED | ids::DAEMON_DOWN | ids::TOO_SLOW => self.is_stopped(false),
            _ => false,
        };
        if !crossed || d.message == STOPPED {
            return d;
        }
        let known = d.id == ids::DAEMON_UNREADABLE || d.message.contains(stopping::STOPPING);
        let said = if known {
            stopped()
        } else {
            stopped().note(d.message)
        };
        d.notes.into_iter().fold(said, Diagnostic::note)
    }
}

const STOPPED: &str = "the project is being stopped, so nothing of it is started any more";

/// That it is, and the way back.
pub(crate) fn stopped() -> Diagnostic {
    Diagnostic::new(ids::DAEMON_DOWN, STOPPED).fix("doze up starts it again")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::stack::{daemon_error, down};
    use doze_control::Error;

    /// What `sleep`, `wake` and the others saw of a daemon that is gone by now.
    #[test]
    fn a_daemon_that_ended_in_order_was_stopped_and_one_that_crashed_was_not() {
        let dir = std::env::temp_dir().join(format!("dz-crossed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let key = StackKey::new(&dir);
        let before = |ran| Before {
            key: key.clone(),
            ran,
            stopping: None,
        };
        let cut = || daemon_error(&Error::Closed("the daemon hung up".into()), Some("api"));
        let refused = |why: &str| {
            let e = Error::Daemon {
                message: why.to_owned(),
                code: String::new(),
            };
            daemon_error(&e, Some("api"))
        };
        let late = || refused(&format!("api is not started: {}", stopping::STOPPING));
        // It ran, and took its pid file with it.
        let ran = before(Some(4242));
        assert_eq!(ran.said(cut()), stopped());
        assert_eq!(ran.said(late()), stopped());
        let own = ran.said(refused("api exited with code 1"));
        assert_eq!(own, stopped().note("api: api exited with code 1"));
        // This command started it, and was talking to it.
        assert_eq!(before(None).said(cut()), stopped());
        // None ran, and the command says so itself.
        assert_eq!(before(None).said(down("doze on")), down("doze on"));
        // What has nothing to do with it.
        let typo = || Diagnostic::new(ids::NO_SUCH_SERVICE, "no service \"ap\"");
        assert_eq!(ran.said(typo()), typo());
        // It crashed: nobody asked it, and its pid file is there.
        std::fs::create_dir_all(key.pid_file().parent().unwrap()).unwrap();
        std::fs::write(key.pid_file(), "4242\n").unwrap();
        assert_eq!(ran.said(cut()), cut());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
