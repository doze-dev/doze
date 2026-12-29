//! A command under way that a person can end: "Stop starting" while a `doze up` waits for an image, or "Stop it now" while a
//! `doze down` waits for a daemon that hangs.

#![allow(clippy::disallowed_methods, reason = "the threads of the command")]

use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// How long a command has to end once it was asked, before it is killed.
const GRACE: Duration = Duration::from_secs(3);
/// How often it is looked at meanwhile.
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// The hand on what an action runs. A clone is the same hand.
#[derive(Debug, Clone, Default)]
pub struct Halt(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    asked: bool,
    /// The command that runs now. It is waited for in here alone, so its pid is its own for as long as it is here.
    child: Option<Child>,
    /// Told when the command was ended.
    over: Option<mpsc::Sender<Part>>,
}

/// What ends the wait for a command.
enum Part {
    Out(Vec<u8>),
    Err(Vec<u8>),
    Ended,
}

/// How a command ended.
pub(super) enum Ended {
    Itself {
        status: ExitStatus,
        out: Vec<u8>,
        err: Vec<u8>,
    },
    /// By [`Halt::end`], or it was not begun.
    Halted,
}

impl Halt {
    /// Ends the command that runs, and has none begin any more: it is asked first, and killed when it does not go. Does
    /// not wait for it.
    pub fn end(&self) {
        let mut s = self.state();
        if std::mem::replace(&mut s.asked, true) || s.child.is_none() {
            return;
        }
        drop(s);
        let this = self.clone();
        let _ = thread::Builder::new()
            .name("doze-desk halt".into())
            .spawn(move || this.end_child());
    }

    /// Whether it was asked to.
    #[must_use]
    pub fn asked(&self) -> bool {
        self.state().asked
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end_child(&self) {
        if let Some(c) = &mut self.state().child {
            // Where nobody can be asked (Windows) it is ended at once.
            if doze_os::process::terminate(c.id()).is_err() {
                let _ = c.kill();
            }
        }
        let until = Instant::now() + GRACE;
        loop {
            let mut s = self.state();
            let Some(c) = &mut s.child else { return };
            match c.try_wait() {
                Ok(None) if Instant::now() < until => {}
                Ok(None) => {
                    let _ = c.kill();
                    let _ = c.wait();
                    break;
                }
                _ => break,
            }
            drop(s);
            thread::sleep(LOOK_EVERY);
        }
        // Not until its output ends: what it started may hold that open.
        if let Some(over) = self.state().over.take() {
            let _ = over.send(Part::Ended);
        }
    }

    /// Runs `cmd` and waits until it ends or is ended.
    pub(super) fn run(&self, cmd: &mut Command) -> io::Result<Ended> {
        let (tell, over) = mpsc::channel();
        {
            let mut s = self.state();
            if s.asked {
                return Ok(Ended::Halted);
            }
            cmd.stdin(Stdio::null());
            let mut c = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
            read(c.stdout.take(), &tell, Part::Out);
            read(c.stderr.take(), &tell, Part::Err);
            s.child = Some(c);
            s.over = Some(tell);
        }
        let (mut out, mut err) = (None, None);
        while out.is_none() || err.is_none() {
            match over.recv() {
                Ok(Part::Out(b)) => out = Some(b),
                Ok(Part::Err(b)) => err = Some(b),
                Ok(Part::Ended) | Err(_) => break,
            }
        }
        self.reap(out.unwrap_or_default(), err.unwrap_or_default())
    }

    /// Once its output is over the command is, a moment later.
    fn reap(&self, out: Vec<u8>, err: Vec<u8>) -> io::Result<Ended> {
        loop {
            let mut s = self.state();
            let ended = match &mut s.child {
                Some(c) => c.try_wait()?,
                None => return Ok(Ended::Halted),
            };
            if let Some(status) = ended {
                (s.child, s.over) = (None, None);
                // One that was over before it heard did what it was to do.
                return Ok(if s.asked && !status.success() {
                    Ended::Halted
                } else {
                    Ended::Itself { status, out, err }
                });
            }
            drop(s);
            thread::sleep(LOOK_EVERY / 10);
        }
    }
}

/// Reads `from` to its end on a thread of its own.
fn read(
    from: Option<impl Read + Send + 'static>,
    tell: &mpsc::Sender<Part>,
    as_: fn(Vec<u8>) -> Part,
) {
    let tell = tell.clone();
    let _ = thread::Builder::new()
        .name("doze-desk output".into())
        .spawn(move || {
            let mut all = Vec::new();
            if let Some(mut f) = from {
                let _ = f.read_to_end(&mut all);
            }
            let _ = tell.send(as_(all));
        });
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        c
    }

    /// Ends `script` once it runs; how it ended, and how long that took.
    fn halted(script: &'static str) -> (Ended, Duration) {
        let h = Halt::default();
        let runs = h.clone();
        let t = thread::spawn(move || runs.run(&mut sh(script)).unwrap());
        while h.state().child.is_none() {
            thread::sleep(LOOK_EVERY);
        }
        // Time for the shell to set its trap.
        thread::sleep(Duration::from_millis(300));
        let began = Instant::now();
        h.end();
        h.end();
        (t.join().unwrap(), began.elapsed())
    }

    #[test]
    fn a_command_that_ends_says_what_it_printed() {
        let h = Halt::default();
        let ran = h.run(&mut sh("echo out; echo err >&2; exit 3")).unwrap();
        let Ended::Itself { status, out, err } = ran else {
            panic!("nobody ended it")
        };
        assert_eq!(status.code(), Some(3));
        assert_eq!((out, err), (b"out\n".to_vec(), b"err\n".to_vec()));
    }

    #[test]
    fn a_command_is_asked_to_end_and_killed_when_it_does_not() {
        let (ended, took) = halted("exec sleep 60");
        assert!(matches!(ended, Ended::Halted) && took < GRACE);
        let (ended, took) = halted("trap '' TERM; while :; do sleep 0.1; done");
        assert!(matches!(ended, Ended::Halted));
        assert!(took >= GRACE && took < GRACE * 3, "{took:?}");
    }

    /// What it started keeps its output open: it is not waited for.
    #[test]
    fn what_a_command_left_behind_is_not_waited_for() {
        let (ended, took) = halted("sleep 8 & exec sleep 60");
        assert!(matches!(ended, Ended::Halted) && took < GRACE);
    }

    #[test]
    fn none_begins_after_the_end() {
        let h = Halt::default();
        h.end();
        assert!(matches!(h.run(&mut sh("exit 0")).unwrap(), Ended::Halted));
        assert!(h.asked());
    }
}
