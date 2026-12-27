//! What a daemon that is stopping says of it, and how it is told to hurry. Its socket is closed by then, and a signal says
//! only "stop": a second one says it once more and changes nothing. So two files in its run folder, there while it stops:
//!
//! | File             | Written by          | Holds                                                         |
//! |------------------|---------------------|---------------------------------------------------------------|
//! | `doze.stopping` | the daemon          | who it is, then the names it still waits for, one a line      |
//! | `doze.stop-now` | `doze down --now`   | who is meant: the pid and the mark of the daemon              |
//!
//! Each begins with the daemon's pid and mark, so one that a killed daemon left says nothing of the next.

use crate::ctl::RunDir;
use doze_engine::Engine;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SAID: &str = "doze.stopping";
const NOW: &str = "doze.stop-now";
/// How often the daemon looks, only while it stops.
const LOOK: Duration = Duration::from_millis(200);

/// The process `pid` as it is now, not one that had its number before.
fn who(pid: u32) -> Option<String> {
    doze_os::identity::mark(pid).map(|mark| format!("{pid} {mark}"))
}

/// What the daemon `pid` of the state folder `dir` still waits for; `None`: it is not known to be stopping (a daemon of an
/// older doze never says).
#[must_use]
pub fn waits_for(dir: &Path, pid: u32) -> Option<Vec<String>> {
    let said = std::fs::read_to_string(RunDir::of(dir).path().join(SAID)).ok()?;
    let mut lines = said.lines().map(str::to_owned);
    (lines.next()? == who(pid)?).then(|| lines.collect())
}

/// Tells the daemon `pid` of the state folder `dir` to cut short what it stops, now or once it is asked to stop.
///
/// # Errors
/// It could not be told.
pub fn hurry(dir: &Path, pid: u32) -> io::Result<()> {
    let who = who(pid).ok_or_else(|| io::Error::other("it cannot be told from another process"))?;
    put(&RunDir::of(dir).path().join(NOW), &who)
}

fn put(file: &Path, text: &str) -> io::Result<()> {
    let mut beside = file.as_os_str().to_owned();
    beside.push(".tmp");
    doze_os::fs::write_private(Path::new(&beside), text.as_bytes())?;
    std::fs::rename(&beside, file)
}

/// The daemon's side: says what it waits for until this is dropped.
pub(crate) struct Stopping {
    run: PathBuf,
    says: tokio::task::JoinHandle<()>,
}

impl Stopping {
    pub(crate) fn begin(engine: &Engine, run: &RunDir) -> Stopping {
        let run = run.path().to_owned();
        let (e, file) = (engine.clone(), run.join(SAID));
        let says = doze_os::task::spawn(async move {
            let Some(who) = who(std::process::id()) else {
                return;
            };
            let mut last = None;
            loop {
                let left = e.left();
                if last.as_ref() != Some(&left) {
                    // Only for who waits: a full disk does not keep anything from stopping.
                    let _ = put(&file, &format!("{who}\n{}", left.join("\n")));
                    last = Some(left);
                }
                tokio::time::sleep(LOOK).await;
            }
        });
        Stopping { run, says }
    }

    /// Comes back once somebody has said `doze down --now` of this daemon.
    pub(crate) async fn told_now(&self) {
        let me = who(std::process::id());
        let file = self.run.join(NOW);
        while std::fs::read_to_string(&file)
            .ok()
            .is_none_or(|said| Some(said) != me)
        {
            tokio::time::sleep(LOOK).await;
        }
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        self.says.abort();
        for file in [SAID, NOW] {
            let _ = std::fs::remove_file(self.run.join(file));
        }
    }
}
