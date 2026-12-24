//! doze's own daemon for the containers projects share, as another stack's daemon reaches it: found where
//! `doze_projects::shared` says, and started when it is not there. Several stacks may need it in the same instant, so
//! it is started under its stack lock, as `doze up` starts any stack's daemon, and whoever comes second finds it running.

use crate::ctl::{self, RunDir, StackLock, Start};
use crate::{LockHolder, lock_holder};
use doze_control::{Client, Connection, Error, Request};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::Notify;

/// How long one waits for another that is starting it, or for one that is stopping to be gone: past what either takes
/// when all is well (a whole stop is 130 s at most).
const TURN: Duration = Duration::from_secs(180);
/// How often the wait is said: whoever starts this stack's daemon takes one that writes nothing for 10 s for hung.
const SAY_EVERY: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How often a daemon that went away between being found and being asked is looked for again.
const TRIES: u32 = 3;

/// Where it is, and which doze starts it.
#[derive(Debug, Clone)]
pub(crate) struct Hidden {
    exe: PathBuf,
    config: PathBuf,
    data: PathBuf,
    run: RunDir,
    /// Told each time something here reached it.
    reached: Arc<Notify>,
}

/// What there is of it when nobody answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Left {
    /// It runs, starts, or is still stopping.
    Running,
    /// It took its pid file with it, as the end of an orderly stop.
    Stopped,
    /// It left its pid file: it did not get to stop.
    Crashed,
}

impl Hidden {
    /// The one of the doze home `home`, started as `exe`. The one place that says where it is.
    pub(crate) fn of(home: &Path, exe: PathBuf) -> Hidden {
        let data = doze_projects::shared::key(home).dir().to_path_buf();
        Hidden {
            exe,
            config: doze_projects::shared::config(home),
            run: RunDir::of(&data),
            data,
            reached: Arc::default(),
        }
    }

    /// A connection to it, started first when it is not there. Blocks.
    pub(crate) fn connect(&self) -> Result<Connection, String> {
        let mut last = String::new();
        for _ in 0..TRIES {
            self.up()?;
            match Client::socket(self.run.socket()).named("stack").dial() {
                Ok(c) => {
                    self.reached.notify_one();
                    return Ok(c);
                }
                Err(e) if gone(&e) => last = e.to_string(),
                Err(e) => return Err(e.to_string()),
            }
            std::thread::sleep(LOOK_EVERY);
        }
        Err(format!(
            "doze's daemon for shared containers keeps going away: {last}"
        ))
    }

    /// Until something here reached it, now or since this was last asked.
    pub(super) async fn reached(&self) {
        self.reached.notified().await;
    }

    /// Connects, starting nothing, and returns when the connection ends. A read that is parked, and no thread.
    pub(super) async fn stay(&self) -> std::io::Result<()> {
        let (mut from, mut to) = doze_os::local_async::connect(&self.run.socket()).await?;
        let hello =
            doze_control::codec::encode(&Request::hello("stack")).map_err(std::io::Error::other)?;
        to.write_all(&hello).await?;
        let mut said = [0u8; 512];
        while from.read(&mut said).await? > 0 {}
        Ok(())
    }

    /// What there is of it now that nobody answers.
    pub(super) fn left(&self) -> Left {
        if lock_holder(&self.data) != LockHolder::Nobody {
            Left::Running
        } else if self.run.pid_file().exists() {
            Left::Crashed
        } else {
            Left::Stopped
        }
    }

    /// It serves: found, waited for while another starts it, or started here.
    fn up(&self) -> Result<(), String> {
        if ctl::running(&self.run) {
            return Ok(());
        }
        let mut turn = Turn::new();
        let _ours = loop {
            let taken = StackLock::try_take(&self.run)
                .map_err(|e| format!("{}: {e}", self.run.path().display()))?;
            if let Some(lock) = taken {
                break lock;
            }
            turn.wait("another project is starting the shared containers")?;
            if ctl::running(&self.run) {
                return Ok(());
            }
        };
        // Started by whoever had the lock; or an earlier one still puts its containers to sleep, and a new one started
        // now would only be told that.
        while lock_holder(&self.data) != LockHolder::Nobody {
            if ctl::running(&self.run) {
                return Ok(());
            }
            turn.wait("the shared containers are being stopped")?;
        }
        let start = Start {
            exe: &self.exe,
            config: &self.config,
            vars: &[],
        };
        ctl::start_apart(&self.run, &start, &mut |line| say(line))
            .map(drop)
            .map_err(|e| format!("doze's daemon for shared containers did not start: {e}"))
    }
}

/// Whether `e` says that the daemon is not there any more, rather than what it answered.
pub(super) fn gone(e: &Error) -> bool {
    matches!(
        e,
        Error::Connect(_) | Error::Io(_) | Error::NoHello(_) | Error::Closed(_)
    )
}

pub(super) fn say(line: &str) {
    crate::say::say(format_args!("shared containers: {line}"));
}

/// A bounded wait that says what it is for.
struct Turn {
    since: Instant,
    said: Option<Instant>,
}

impl Turn {
    fn new() -> Turn {
        Turn {
            since: Instant::now(),
            said: None,
        }
    }

    fn wait(&mut self, why: &str) -> Result<(), String> {
        if self.since.elapsed() >= TURN {
            return Err(format!("{why}, and it took longer than {TURN:?}"));
        }
        if self.said.is_none_or(|t| t.elapsed() >= SAY_EVERY) {
            self.said = Some(Instant::now());
            say(why);
        }
        std::thread::sleep(LOOK_EVERY);
        Ok(())
    }
}

/// `f` on a thread of its own: it may wait minutes for another process, and the daemon has four threads for blocking
/// work in all. It runs on when nobody waits any more.
pub(super) async fn apart<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("doze-shared".into())
        .spawn(move || drop(tx.send(f())))
        .map_err(|e| format!("a thread to ask on: {e}"))?;
    rx.await
        .unwrap_or_else(|_| Err("the thread that asked ended".into()))
}
