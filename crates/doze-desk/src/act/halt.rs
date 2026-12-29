//! A command under way that a person can end: "Stop starting" while a `doze up` waits for an image, or "Stop it now" while a
//! `doze down` waits for a daemon that hangs.
//!
//! Who ends it is the thread that draws, so nothing that may take time is done under a lock here: a program is started,
//! waited for and killed by the thread that runs it, and [`Halt::end`] leaves that thread a word.

#![allow(clippy::disallowed_methods, reason = "the threads of the command")]

use std::io::{self, BufRead as _, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::apart::{self, lock};

/// How long a command has to end once it was asked, before it is killed.
const GRACE: Duration = Duration::from_secs(3);
/// How long one that was killed is waited for: it goes at once, unless it waits for a disk.
const DIES_WITHIN: Duration = Duration::from_secs(1);
/// How often it is looked at meanwhile.
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// The hand on what an action runs. A clone is the same hand.
#[derive(Debug, Clone, Default)]
pub struct Halt(Arc<State>);

#[derive(Debug, Default)]
struct State {
    asked: AtomicBool,
    /// A command that was begun has not ended, whoever still waits for it.
    there: AtomicBool,
    /// The last line it said of what it is at.
    says: Mutex<Option<String>>,
    /// Tells the thread that waits now to stop waiting.
    tells: Mutex<Option<mpsc::Sender<Part>>>,
}

/// What ends the wait for a command, or a part of it.
enum Part {
    Out(Vec<u8>),
    Err(Vec<u8>),
    Done,
    /// [`Halt::end`] was called.
    Stop,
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

/// Work on another thread, seen from both.
enum Slot<T> {
    Waited,
    Done(T),
    /// Nobody waits for it any more.
    Left,
}

impl Halt {
    /// Ends the command that runs, and has none begin any more: it is asked first, and killed when it does not go. Waits
    /// for nothing.
    pub fn end(&self) {
        if self.0.asked.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(waits) = &*lock(&self.0.tells) {
            let _ = waits.send(Part::Stop);
        }
    }

    /// Whether it was asked to.
    #[must_use]
    pub fn asked(&self) -> bool {
        self.0.asked.load(Ordering::SeqCst)
    }

    /// Whether a command that was begun is still there, though nobody may wait for it: killed, and the system has not
    /// ended it, or its start hangs.
    #[must_use]
    pub fn is_there(&self) -> bool {
        self.0.there.load(Ordering::SeqCst)
    }

    /// What the command said last on its way: what it waits for, or fetches.
    #[must_use]
    pub fn says(&self) -> Option<String> {
        lock(&self.0.says).clone().filter(|_| !self.asked())
    }

    /// Notes what it is at.
    pub(super) fn hears(&self, line: &str) {
        *lock(&self.0.says) = Some(line.to_owned());
    }

    /// Where the thread that waits hears that it is over, or that it was ended, also when that was before.
    fn listen(&self) -> (mpsc::Sender<Part>, mpsc::Receiver<Part>) {
        let (tell, told) = mpsc::channel();
        *lock(&self.0.tells) = Some(tell.clone());
        if self.asked() {
            let _ = tell.send(Part::Stop);
        }
        (tell, told)
    }

    /// Does `work` on a thread of its own and waits until it is done, or [`Halt::end`] is called: `None` then, and `late`
    /// has what it still gives.
    pub(super) fn wait<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        late: impl FnOnce(T) + Send + 'static,
    ) -> io::Result<Option<T>> {
        let (tell, told) = self.listen();
        let slot = Arc::new(Mutex::new(Slot::Waited));
        let theirs = Arc::clone(&slot);
        let begun = apart::start("doze-desk command", move || {
            crate::drawing::not_here("a command is run");
            let done = work();
            let mut slot = lock(&theirs);
            if matches!(*slot, Slot::Left) {
                drop(slot);
                return late(done);
            }
            *slot = Slot::Done(done);
            drop(slot);
            let _ = tell.send(Part::Done);
        });
        if !begun {
            return Err(io::Error::other("no thread could be started"));
        }
        let _ = told.recv();
        match std::mem::replace(&mut *lock(&slot), Slot::Left) {
            Slot::Done(done) => Ok(Some(done)),
            Slot::Waited | Slot::Left => Ok(None),
        }
    }

    /// What `cmd` printed, when it ended by itself.
    pub fn output(&self, cmd: Command) -> Option<Vec<u8>> {
        match self.run(cmd) {
            Ok(Ended::Itself { out, .. }) => Some(out),
            _ => None,
        }
    }

    /// Runs `cmd` and waits until it ends or is ended.
    pub(super) fn run(&self, mut cmd: Command) -> io::Result<Ended> {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        self.run_begun(move || cmd.spawn())
    }

    /// The same of what `begin` starts. That is waited for apart: where the folder it is to begin in is on a disk that
    /// hangs, it never comes back.
    fn run_begun(
        &self,
        begin: impl FnOnce() -> io::Result<Child> + Send + 'static,
    ) -> io::Result<Ended> {
        if self.asked() {
            return Ok(Ended::Halted);
        }
        self.0.there.store(true, Ordering::SeqCst);
        let this = self.clone();
        let late = move |begun: io::Result<Child>| {
            if let Ok(mut c) = begun {
                let _ = c.kill();
                let _ = c.wait();
            }
            this.gone();
        };
        let begun = self.wait(begin, late);
        let mut c = match begun {
            Ok(Some(Ok(c))) => c,
            Ok(None) => return Ok(Ended::Halted),
            Ok(Some(Err(e))) | Err(e) => {
                self.gone();
                return Err(e);
            }
        };
        let (tell, told) = self.listen();
        read(c.stdout.take(), &tell, Part::Out, |_| {});
        let this = self.clone();
        read(c.stderr.take(), &tell, Part::Err, move |l| this.hears(l));
        drop(tell);
        self.see_out(c, &told)
    }

    /// Waits for `c`, whose output `told` brings.
    fn see_out(&self, mut c: Child, told: &mpsc::Receiver<Part>) -> io::Result<Ended> {
        let (mut out, mut err, mut stop) = (None, None, false);
        while !stop && (out.is_none() || err.is_none()) {
            match told.recv() {
                Ok(Part::Out(b)) => out = Some(b),
                Ok(Part::Err(b)) => err = Some(b),
                _ => stop = true,
            }
        }
        // Once its output is over the command is, a moment later.
        let status = loop {
            if stop {
                match self.put_down(c) {
                    Some(status) => break status,
                    None => return Ok(Ended::Halted),
                }
            }
            if let Some(status) = c.try_wait()? {
                self.gone();
                break status;
            }
            stop = matches!(told.recv_timeout(LOOK_EVERY / 10), Ok(Part::Stop));
        };
        // One that was over before it heard did what it was to do.
        Ok(if self.asked() && !status.success() {
            Ended::Halted
        } else {
            let (out, err) = (out.unwrap_or_default(), err.unwrap_or_default());
            Ended::Itself { status, out, err }
        })
    }

    /// Asks `c` to end, and kills it when it does not. How it ended; `None` when the system does not end it, which is then
    /// waited for apart.
    fn put_down(&self, mut c: Child) -> Option<ExitStatus> {
        // Where nobody can be asked (Windows) it is ended at once.
        if doze_os::process::terminate(c.id()).is_err() {
            let _ = c.kill();
        }
        let ended = goes(&mut c, GRACE).or_else(|| {
            let _ = c.kill();
            goes(&mut c, DIES_WITHIN)
        });
        if ended.is_some() {
            self.gone();
            return ended;
        }
        let this = self.clone();
        let _ = apart::start("doze-desk left", move || {
            let _ = c.wait();
            this.gone();
        });
        None
    }

    fn gone(&self) {
        self.0.there.store(false, Ordering::SeqCst);
    }
}

/// How `c` ended, when it does within `limit`.
fn goes(c: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let until = Instant::now() + limit;
    loop {
        match c.try_wait() {
            Ok(None) if Instant::now() < until => thread::sleep(LOOK_EVERY),
            ended => return ended.ok().flatten(),
        }
    }
}

/// Reads `from` to its end on a thread of its own, each line of it `heard` as it comes. With no thread to be had it is
/// taken to have said nothing.
fn read(
    from: Option<impl Read + Send + 'static>,
    tell: &mpsc::Sender<Part>,
    as_: fn(Vec<u8>) -> Part,
    heard: impl Fn(&str) + Send + 'static,
) {
    let theirs = tell.clone();
    let begun = apart::start("doze-desk output", move || {
        let mut all = Vec::new();
        let mut from = from.map(io::BufReader::new);
        while let Some(f) = &mut from {
            let at = all.len();
            let more = f.read_until(b'\n', &mut all);
            let line = String::from_utf8_lossy(all.get(at..).unwrap_or_default());
            let line = line.trim().trim_start_matches(['›', '→', ' ']);
            if !line.is_empty() {
                heard(line);
            }
            if !matches!(more, Ok(1..)) {
                break;
            }
        }
        let _ = theirs.send(as_(all));
    });
    if !begun {
        let _ = tell.send(as_(Vec::new()));
    }
}

#[cfg(all(test, unix))]
#[path = "halt_tests.rs"]
mod tests;
