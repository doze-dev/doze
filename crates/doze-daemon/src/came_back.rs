//! What a daemon that brings its project back after a restart (`crate::asleep`) knows of the run before, and what it does
//! with it:
//!
//! | Before the restart                                       | After it                                              |
//! |----------------------------------------------------------|-------------------------------------------------------|
//! | a block was off (`doze off`)                             | it is off                                             |
//! | a block was pinned (`doze pin`)                          | it is pinned: once awake it stays so                  |
//! | a block that no connection wakes ran (a worker, no port) | it is asleep, and wakes with the project's first use  |
//!
//! The first use is a connection that wakes a block, or a person's wake (`doze wake`, `doze task`, the app). To look at the
//! project is none. Without this, a web app that is back would queue work for a worker that nobody sees asleep.
//!
//! It is in `run/came-back`, a word and a name to a line, written when a person says it and when such a block starts or
//! stops. What a stop of the whole daemon does to the blocks is not written: they ran until then. A daemon that a person
//! starts takes nothing from the run before, as ever.

use crate::ctl::RunDir;
use doze_engine::events::Kind;
use doze_engine::{Cause, Engine, State};
use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast::error::RecvError;

/// The file's name in the project's `run`.
pub const FILE: &str = "came-back";

/// How long a block that ran is down before it is written that it does not run.
const LEFT_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// The names under each word.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Before {
    off: BTreeSet<String>,
    pinned: BTreeSet<String>,
    ran: BTreeSet<String>,
    /// The daemon that wrote it was started with nobody there: its number.
    asleep: Option<u32>,
}

impl Before {
    fn read(run: &RunDir) -> Before {
        let text = std::fs::read_to_string(run.path().join(FILE)).unwrap_or_default();
        let mut b = Before::default();
        for (word, name) in text.lines().filter_map(|l| l.split_once(' ')) {
            let name = name.to_owned();
            match word {
                "off" => drop(b.off.insert(name)),
                "pinned" => drop(b.pinned.insert(name)),
                "ran" => drop(b.ran.insert(name)),
                "asleep" => b.asleep = name.parse().ok(),
                _ => {}
            }
        }
        b
    }

    fn text(&self) -> String {
        let asleep = self.asleep.map(|pid| pid.to_string());
        let words = [
            ("off", &self.off),
            ("pinned", &self.pinned),
            ("ran", &self.ran),
        ];
        let names = words
            .into_iter()
            .flat_map(|(word, names)| names.iter().map(move |n| (word, n)));
        let all = names.chain(asleep.iter().map(|pid| ("asleep", pid)));
        all.map(|(word, name)| format!("{word} {name}\n")).collect()
    }
}

/// Whether the daemon `pid` of the project whose run folder is `run` was started with nobody there, in the environment of
/// the person's login shell and not of a terminal.
#[must_use]
pub fn is_asleep(run: &RunDir, pid: u32) -> bool {
    Before::read(run).asleep == Some(pid)
}

/// What this daemon keeps for the next one.
#[derive(Debug)]
pub(crate) struct Kept {
    file: PathBuf,
    now: Mutex<Now>,
}

#[derive(Debug)]
struct Now {
    said: Before,
    /// Nobody has used the project since it came back: what `ran` waits for that.
    waits: bool,
    /// The daemon stops: what the blocks do from here on is its doing.
    closed: bool,
}

impl Kept {
    /// For the daemon that starts now, with what the run before had on `engine` before anybody can wake anything.
    pub(crate) async fn start(run: &RunDir, engine: &Engine) -> Arc<Kept> {
        let kept = Arc::new(Kept::begin(run, crate::asleep::is()));
        kept.apply(engine).await;
        kept.clone().follow(engine);
        kept
    }

    /// From here on; `asleep`: this daemon brings the project back, and goes on from what the one before it wrote.
    fn begin(run: &RunDir, asleep: bool) -> Kept {
        let mut said = match asleep {
            true => Before::read(run),
            false => Before::default(),
        };
        said.asleep = asleep.then(std::process::id);
        let kept = Kept {
            file: run.path().join(FILE),
            now: Mutex::new(Now {
                waits: asleep && !said.ran.is_empty(),
                said,
                closed: false,
            }),
        };
        kept.write(&crate::lock(&kept.now).said);
        kept
    }

    /// Written whole and on the disk, for the power may go. Best effort: without it a block that was off is asleep after a
    /// restart.
    fn write(&self, said: &Before) {
        let new = self.file.with_extension("tmp");
        let whole = || {
            let mut to = std::fs::File::create(&new)?;
            to.write_all(said.text().as_bytes())?;
            to.sync_all()?;
            std::fs::rename(&new, &self.file)
        };
        if let Err(e) = whole() {
            crate::say::say(format_args!("{}: {e}", self.file.display()));
        }
    }

    fn change(&self, how: impl FnOnce(&mut Now)) {
        let mut now = crate::lock(&self.now);
        if now.closed {
            return;
        }
        let was = now.said.clone();
        how(&mut now);
        if now.said != was {
            self.write(&now.said);
        }
    }

    /// A person turned `name` off, or on.
    pub(crate) fn off(&self, name: &str, off: bool) {
        self.change(|n| set(&mut n.said.off, name, off));
    }

    /// A person pinned `name`, or let go of it.
    pub(crate) fn pinned(&self, name: &str, pinned: bool) {
        self.change(|n| set(&mut n.said.pinned, name, pinned));
    }

    /// Whether `name` wakes with the first use, which has not been yet.
    pub(crate) fn waits(&self, name: &str) -> bool {
        let now = crate::lock(&self.now);
        now.waits && now.said.ran.contains(name) && !now.said.off.contains(name)
    }

    /// The daemon stops.
    pub(crate) fn close(&self) {
        crate::lock(&self.now).closed = true;
    }

    async fn apply(&self, engine: &Engine) {
        let said = crate::lock(&self.now).said.clone();
        for name in &said.off {
            let _ = engine.set_off(name, true).await;
        }
        for name in &said.pinned {
            if engine.get(name).is_some_and(|i| !i.keep_awake) {
                let _ = engine.toggle_pin(name);
            }
        }
    }

    /// Follows `engine`: wakes what waits at the first use, then writes down which of the blocks that no connection wakes
    /// run. Subscribed before it returns, so that no use is missed.
    fn follow(self: Arc<Self>, engine: &Engine) {
        let (uses, moves) = (engine.events(), engine.transitions());
        let engine = engine.clone();
        doze_os::task::spawn(async move {
            if crate::lock(&self.now).waits {
                first_use(uses).await;
                self.wake(&engine).await;
            }
            self.note(&engine, moves).await;
        });
    }

    /// Wakes what waits. What each needs comes first, as at any wake.
    async fn wake(&self, engine: &Engine) {
        let ran: Vec<String> = {
            let now = crate::lock(&self.now);
            let ran = now.said.ran.difference(&now.said.off);
            ran.filter(|_| !now.closed).cloned().collect()
        };
        for name in ran.iter().filter(|n| engine.get(n).is_some()) {
            crate::say::say(format_args!(
                "{name} wakes with the first use of the project: it ran before the restart"
            ));
            if let Err(e) = engine.wake(name, Cause::None).await {
                crate::say::say(format_args!("{name}: {e}"));
            }
        }
        crate::lock(&self.now).waits = false;
        engine.nudge();
    }

    async fn note(
        &self,
        engine: &Engine,
        mut moves: tokio::sync::broadcast::Receiver<doze_engine::Instance>,
    ) {
        loop {
            let mut run = by_themselves(engine);
            let was = crate::lock(&self.now).said.ran.clone();
            if !was.is_subset(&run) {
                // A computer that goes off ends the blocks and this daemon in any order: that is no stop of theirs.
                tokio::time::sleep(LEFT_FOR).await;
                run = by_themselves(engine);
            }
            self.change(|n| n.said.ran = run);
            // One that was missed is in the next look.
            if let Err(RecvError::Closed) = moves.recv().await {
                return;
            }
        }
    }
}

fn set(names: &mut BTreeSet<String>, name: &str, has: bool) {
    match has {
        true => drop(names.insert(name.to_owned())),
        false => drop(names.remove(name)),
    }
}

/// Until a connection or a person wakes something.
async fn first_use(mut events: tokio::sync::broadcast::Receiver<doze_engine::Event>) {
    loop {
        match events.recv().await {
            Ok(e) if e.kind != Kind::Wake => {}
            Ok(e) if !matches!(e.cause, Cause::Connection | Cause::Command) => {}
            // So much happened that some of it was missed: it is in use.
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            Err(RecvError::Closed) => return std::future::pending().await,
        }
    }
}

/// The blocks that run and that no connection could wake.
fn by_themselves(engine: &Engine) -> BTreeSet<String> {
    let stack = engine.stack();
    let mut all = engine.snapshot();
    all.retain(|i| {
        let svc = stack.service(&i.name);
        let no_connection = svc.is_some_and(|svc| {
            use doze_engine::stack::Kind;
            let task = matches!(svc.kind, Kind::Task(_) | Kind::Outside(_));
            !task && !doze_engine::process::wakes_by_connection(svc)
        });
        let up = i.state.running() || matches!(i.state, State::Booting | State::Crashing);
        up && no_connection
    });
    all.into_iter().map(|i| i.name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daemon_that_brings_back_goes_on_from_the_one_before_and_no_other_does() {
        let dir = tempfile::tempdir().unwrap();
        let run = RunDir::of(dir.path());
        std::fs::create_dir_all(run.path()).unwrap();
        let first = Kept::begin(&run, false);
        assert!(!is_asleep(&run, std::process::id()));
        first.off("db", true);
        first.off("web", true);
        first.off("web", false);
        first.pinned("cache", true);
        first.change(|n| n.said.ran = ["db".to_owned(), "worker".to_owned()].into());
        // Its stop is no word of anybody's.
        first.close();
        first.off("cache", true);
        first.change(|n| n.said.ran.clear());

        let back = Kept::begin(&run, true);
        assert!(is_asleep(&run, std::process::id()));
        assert!(back.waits("worker") && !back.waits("db") && !back.waits("web"));
        let said = crate::lock(&back.now).said.clone();
        assert_eq!(said.off, ["db".to_owned()].into());
        assert_eq!(said.pinned, ["cache".to_owned()].into());
        // Nobody used it, and the computer restarts again.
        let again = Kept::begin(&run, true);
        assert!(again.waits("worker"));

        Kept::begin(&run, false);
        assert_eq!(Before::read(&run), Before::default());
    }
}
