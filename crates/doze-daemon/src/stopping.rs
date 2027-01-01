//! What a daemon that is stopping says of it, how it is asked, and how it is told to hurry. Its socket is closed by then, and
//! a signal says only "stop": a second one says it once more and changes nothing. A daemon of an older doze does not say
//! that it stops, and takes a second signal for a hurry: what has not stopped 2 s later is killed. So nobody signals one
//! twice who does not mean that ([`ask`]). Three files in its run folder, there while it stops:
//!
//! | File             | Written by          | Holds                                                         |
//! |------------------|---------------------|---------------------------------------------------------------|
//! | `doze.stopping` | the daemon          | who it is, then the names it still waits for, one a line      |
//! | `doze.asked`    | who asked it first  | who was asked                                                 |
//! | `doze.stop-now` | `doze down --now`   | who is meant: the pid and the mark of the daemon              |
//!
//! Each begins with the daemon's pid and mark, so one that a killed daemon left says nothing of the next.

use crate::ctl::RunDir;
use doze_engine::Engine;
/// Why it starts nothing any more.
pub use doze_engine::STOPPING;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SAID: &str = "doze.stopping";
const NOW: &str = "doze.stop-now";
pub(crate) const ASKED: &str = "doze.asked";
/// What a daemon waits for last, which is no block.
pub const THE_ENGINES: &str = "what the containers engine still has up";
/// A daemon that was asked says that it stops within this, or is of an older doze and never does.
const SAYS_WITHIN: Duration = Duration::from_secs(3);
/// How often the daemon looks, only while it stops.
const LOOK: Duration = Duration::from_millis(200);

/// The process `pid` as it is now, not one that had its number before.
pub(crate) fn who(pid: u32) -> Option<String> {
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

/// Whether the daemon `pid` of the state folder `dir` stops, or was asked to.
#[must_use]
pub fn is_asked(dir: &Path, pid: u32) -> bool {
    let asked = || std::fs::read_to_string(RunDir::of(dir).path().join(ASKED)).ok();
    waits_for(dir, pid).is_some() || who(pid).is_some_and(|who| asked() == Some(who))
}

/// Whether the daemon that had the number `pid`, and is gone, was asked to stop: it did not get to take these files with it.
#[must_use]
pub fn was_asked(dir: &Path, pid: u32) -> bool {
    let run = RunDir::of(dir);
    let its = |file: &str| {
        let text = std::fs::read_to_string(run.path().join(file)).unwrap_or_default();
        text.split(' ').next() == Some(&pid.to_string())
    };
    its(SAID) || its(ASKED)
}

/// Asks the daemon `pid` of the state folder `dir` to stop, unless somebody did: whoever asks, asks here.
///
/// # Errors
/// It could not be signalled.
pub fn ask(dir: &Path, pid: u32) -> io::Result<()> {
    if is_asked(dir, pid) {
        return Ok(());
    }
    let file = RunDir::of(dir).path().join(ASKED);
    // Before the signal. Where it cannot be written (a full disk) it is asked all the same.
    if let Some(who) = who(pid)
        && let Ok(false) = first(&file, &who)
    {
        return Ok(());
    }
    doze_os::process::terminate(pid).inspect_err(|_| {
        let _ = std::fs::remove_file(&file);
    })
}

/// Writes `who` in `file`; `false`: another did a moment before. What an earlier daemon left there goes.
fn first(file: &Path, who: &str) -> io::Result<bool> {
    let mine = file.with_extension(format!("asked-{}", std::process::id()));
    doze_os::fs::write_private(&mine, who.as_bytes())?;
    // With all of it in it from its first moment, and only where there is none.
    let linked = std::fs::hard_link(&mine, file).or_else(|e| match e.kind() {
        io::ErrorKind::AlreadyExists if std::fs::read_to_string(file)? != who => {
            std::fs::remove_file(file)?;
            std::fs::hard_link(&mine, file)
        }
        _ => Err(e),
    });
    let _ = std::fs::remove_file(&mine);
    match linked {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        linked => linked.map(|()| true),
    }
}

/// Asks the daemon `pid` of the state folder `dir` to stop and to cut short what it stops. It blocks, for a moment.
///
/// # Errors
/// It could not be told.
pub fn hurry(dir: &Path, pid: u32) -> io::Result<()> {
    let who = who(pid).ok_or_else(|| io::Error::other("it cannot be told from another process"))?;
    put(&RunDir::of(dir).path().join(NOW), &who)?;
    ask(dir, pid)?;
    let asked = Instant::now();
    while doze_os::process::alive(pid) && waits_for(dir, pid).is_none() {
        if asked.elapsed() > SAYS_WITHIN {
            // Of an older doze: that is how it is told. One of this doze that only starts hears nothing new.
            return doze_os::process::terminate(pid);
        }
        std::thread::sleep(LOOK);
    }
    Ok(())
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
    says: Arc<Mutex<Says>>,
    writes: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct Says {
    /// What it waits for once nothing of the engine is left.
    last: Option<&'static str>,
    /// Nothing is written any more: a task that is told to end may be in the middle of a write.
    over: bool,
}

/// `doze.stopping`, written anew when what is in it changes.
struct Page {
    engine: Engine,
    file: PathBuf,
    who: Option<String>,
    says: Arc<Mutex<Says>>,
    before: Option<Vec<String>>,
}

impl Page {
    fn write(&mut self) {
        let mut left = self.engine.left();
        // Held until it is written, so that whoever says that it is over finds the file and takes it away.
        let says = crate::lock(&self.says);
        left.extend(says.last.map(str::to_owned));
        if let Some(who) = &self.who
            && !says.over
            && self.before.as_ref() != Some(&left)
        {
            // Only for who waits: a full disk does not keep anything from stopping.
            let _ = put(&self.file, &format!("{who}\n{}", left.join("\n")));
            self.before = Some(left);
        }
    }
}

impl Stopping {
    /// It is written down before `say` says it, and before anything ends: whoever hears of it, or asks from now on, finds
    /// that it stops, and what it waits for.
    pub(crate) fn begin(engine: &Engine, run: &RunDir, say: &mut dyn FnMut()) -> Stopping {
        let run = run.path().to_owned();
        let says = Arc::new(Mutex::new(Says::default()));
        let mut page = Page {
            engine: engine.clone(),
            file: run.join(SAID),
            who: who(std::process::id()),
            says: says.clone(),
            before: None,
        };
        page.write();
        say();
        let writes = doze_os::task::spawn(async move {
            loop {
                tokio::time::sleep(LOOK).await;
                page.write();
            }
        });
        Stopping { run, says, writes }
    }

    /// From now on it waits for `what`, too.
    pub(crate) fn waits_for(&self, what: &'static str) {
        crate::lock(&self.says).last = Some(what);
    }

    /// Comes back once somebody has said `doze down --now` of this daemon.
    pub(crate) async fn told_now(&self) {
        while !self.is_told_now() {
            tokio::time::sleep(LOOK).await;
        }
    }

    /// Whether somebody has. It is written before the daemon is asked to stop ([`hurry`]).
    pub(crate) fn is_told_now(&self) -> bool {
        let said = std::fs::read_to_string(self.run.join(NOW)).ok();
        said.is_some() && said == who(std::process::id())
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        self.writes.abort();
        crate::lock(&self.says).over = true;
        for file in [SAID, NOW, ASKED] {
            let _ = std::fs::remove_file(self.run.join(file));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A second `doze down` that comes the moment the daemon says that it stops finds that it does.
    #[tokio::test]
    async fn that_it_stops_is_written_down_before_it_is_said() {
        let dir = std::env::temp_dir().join(format!("dz-stopping-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let run = RunDir::of(&dir);
        std::fs::create_dir_all(run.path()).unwrap();
        let engine = Engine::builder("t", dir.clone()).build().unwrap();
        let me = std::process::id();
        assert!(!is_asked(&dir, me));
        let mut found = None;
        let stopping = Stopping::begin(&engine, &run, &mut || found = waits_for(&dir, me));
        assert_eq!(found, Some(Vec::new()));
        // The task writes once more as it is told to end.
        let mut late = Page {
            engine: engine.clone(),
            file: run.path().join(SAID),
            who: who(me),
            says: stopping.says.clone(),
            before: None,
        };
        drop(stopping);
        late.write();
        assert!(!is_asked(&dir, me));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
