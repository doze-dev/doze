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
//! project is none. Without this, a web app that is back would queue work for a worker that nobody sees asleep. A person who
//! puts the project to sleep while they wake ends that: the rest stays asleep. One that did not start is tried again after
//! the next restart.
//!
//! It is in `run/came-back`, a word and a name to a line, written when a person says it and when such a block starts or
//! stops. A person's sleep counts from the moment they ask for it. What a stop of the whole daemon does to the blocks is not written: they ran until then. A daemon that a person
//! starts takes nothing from the run before, as ever; only the one that `doze up` puts in the place of a daemon that brought
//! the project back ([`ARG`]) has what was off and pinned from that. Such a daemon goes when it is asked to
//! (`give_way`), and not when anything of the project is awake.

use crate::Daemon;
use crate::ctl::RunDir;
use doze_control::{Response, fault};
use doze_engine::events::Kind;
use doze_engine::{Cause, Engine, State};
use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

/// The word on the command line of a daemon that takes the place of one that brought its project back.
pub const ARG: &str = "--in-its-place";

static IN_ITS_PLACE: AtomicBool = AtomicBool::new(false);

/// This process is such a daemon when `args` say so.
pub(crate) fn told(args: &[String]) {
    if args.iter().any(|a| a == ARG) {
        IN_ITS_PLACE.store(true, Ordering::Relaxed);
    }
}

/// How a daemon comes to be, for what it takes from the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// A person started it.
    Person,
    /// It brings the project back ([`crate::asleep`]).
    Asleep,
    /// It takes the place of such a one ([`ARG`]).
    InItsPlace,
}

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
    /// A person put the project to sleep: what waits for its first use stays asleep.
    ends: watch::Sender<bool>,
    /// Nothing waits any more.
    over: watch::Sender<bool>,
}

#[derive(Debug)]
struct Now {
    said: Before,
    /// Nobody has used the project since it came back, or what `ran` still wakes: what it waits for is not over.
    waits: bool,
    /// The first use was, and what waited is being woken.
    waking: bool,
    /// What a person put to sleep meanwhile, which is not woken any more.
    asleep: BTreeSet<String>,
    /// What a person's sleep is stopping: it may run for a moment yet, and is not written as running.
    stopping: BTreeSet<String>,
    /// What waited and did not start: it is tried again after the next restart.
    failed: BTreeSet<String>,
    /// The daemon stops: what the blocks do from here on is its doing.
    closed: bool,
}

impl Kept {
    /// For the daemon that starts now, with what the run before had on `engine` before anybody can wake anything.
    pub(crate) async fn start(run: &RunDir, engine: &Engine) -> Arc<Kept> {
        let how = match () {
            () if crate::asleep::is() => How::Asleep,
            () if IN_ITS_PLACE.load(Ordering::Relaxed) => How::InItsPlace,
            () => How::Person,
        };
        let kept = Arc::new(Kept::begin(run, how));
        kept.apply(engine).await;
        kept.clone().follow(engine);
        kept
    }

    /// From here on, going on from what the one before wrote as `how` says.
    fn begin(run: &RunDir, how: How) -> Kept {
        let asleep = how == How::Asleep;
        let mut said = match how {
            How::Person => Before::default(),
            How::Asleep => Before::read(run),
            How::InItsPlace => Before {
                ran: BTreeSet::new(),
                ..Before::read(run)
            },
        };
        said.asleep = asleep.then(std::process::id);
        let waits = asleep && !said.ran.is_empty();
        let kept = Kept {
            file: run.path().join(FILE),
            now: Mutex::new(Now {
                waits,
                waking: false,
                asleep: BTreeSet::new(),
                stopping: BTreeSet::new(),
                failed: BTreeSet::new(),
                said,
                closed: false,
            }),
            ends: watch::Sender::new(false),
            over: watch::Sender::new(!waits),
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

    /// Whether `name` wakes with the first use.
    pub(crate) fn waits(&self, name: &str) -> bool {
        let now = crate::lock(&self.now);
        now.waits
            && now.said.ran.contains(name)
            && !now.said.off.contains(name)
            && !now.asleep.contains(name)
    }

    /// A person puts `name` to sleep, or all (`""`). That is written at once, before anything stops: they may be about to
    /// switch the computer off. Once the first use was, what they put to sleep stays so: this comes back when nothing more
    /// of it is woken here, and what had begun is then the engine's to stop. Before the first use there is nothing to end:
    /// it is asleep, and goes on waiting. [`Self::slept`] follows.
    pub(crate) async fn put_to_sleep(&self, engine: &Engine, name: &str) {
        let all = name.is_empty();
        let mut ends = false;
        self.change(|now| {
            now.failed.retain(|n| !all && n != name);
            if now.waits && !(now.waking || is_awake(engine)) {
                return;
            }
            if all {
                now.stopping.extend(by_themselves(engine));
                now.said.ran.clear();
            } else {
                now.stopping.insert(name.to_owned());
                now.said.ran.remove(name);
            }
            if now.waits && !all {
                now.asleep.insert(name.to_owned());
            }
            ends = now.waits && all;
        });
        if ends {
            self.ends.send_replace(true);
            let _ = self.over.subscribe().wait_for(|over| *over).await;
        }
    }

    /// That sleep is done, or did not work: what runs now runs.
    pub(crate) fn slept(&self, engine: &Engine, name: &str) {
        crate::lock(&self.now)
            .stopping
            .retain(|n| !name.is_empty() && n != name);
        self.write_down(engine, false);
    }

    /// The daemon stops.
    pub(crate) fn close(&self) {
        crate::lock(&self.now).closed = true;
    }

    async fn apply(&self, engine: &Engine) {
        let said = {
            let mut now = crate::lock(&self.now);
            // One that is not in doze.hcl any more.
            let is = |n: &String| engine.get(n).is_some();
            now.said.off.retain(is);
            now.said.pinned.retain(is);
            now.said.clone()
        };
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
                let mut ends = self.ends.subscribe();
                tokio::select! {
                    () = first_use(uses) => {}
                    _ = ends.wait_for(|ends| *ends) => {}
                }
                self.wake(&engine).await;
                self.over.send_replace(true);
                engine.nudge();
            }
            self.note(&engine, moves).await;
        });
    }

    /// Wakes what waits. What each needs comes first, as at any wake.
    async fn wake(&self, engine: &Engine) {
        let ran = {
            let mut now = crate::lock(&self.now);
            now.waking = true;
            now.said.ran.clone()
        };
        let mut ends = self.ends.subscribe();
        for name in ran.iter().filter(|n| engine.get(n).is_some()) {
            if crate::lock(&self.now).closed || !self.waits(name) {
                continue;
            }
            crate::say::say(format_args!(
                "{name} wakes with the first use of the project: it ran before the restart"
            ));
            let woken = tokio::select! {
                biased;
                _ = ends.wait_for(|ends| *ends) => break,
                woken = engine.wake(name, Cause::None) => woken,
            };
            if let Err(e) = woken {
                crate::say::say(format_args!("{name}: {e}"));
                let mut now = crate::lock(&self.now);
                if !now.asleep.contains(name) {
                    now.failed.insert(name.clone());
                }
            }
        }
        let mut now = crate::lock(&self.now);
        (now.waits, now.waking) = (false, false);
    }

    async fn note(
        &self,
        engine: &Engine,
        mut moves: tokio::sync::broadcast::Receiver<doze_engine::Instance>,
    ) {
        loop {
            if !self.write_down(engine, false) {
                // A computer that goes off ends the blocks and this daemon in any order: that is no stop of theirs.
                tokio::time::sleep(LEFT_FOR).await;
                self.write_down(engine, true);
            }
            // One that was missed is in the next look.
            if let Err(RecvError::Closed) = moves.recv().await {
                return;
            }
        }
    }
}

impl Kept {
    /// Writes which of the blocks that no connection wakes run; false, and nothing is written, when one is down that ran, but
    /// for `left`: it has been for a while.
    fn write_down(&self, engine: &Engine, left: bool) -> bool {
        let mut done = true;
        self.change(|n| {
            // While it still waits, what is written is what it waits for.
            if n.waits {
                return;
            }
            let mut run = by_themselves(engine);
            run.retain(|name| !n.stopping.contains(name));
            done = left || n.said.ran.difference(&n.failed).all(|r| run.contains(r));
            if done {
                n.failed
                    .retain(|f| !run.contains(f) && !n.said.off.contains(f));
                n.said.ran = run.union(&n.failed).cloned().collect();
            }
        });
        done
    }
}

/// `give_way`: this daemon, which brought its project back, ends for a person's own, unless anything is awake or somebody is
/// being served. A connection that comes later than this is not let in, so none is cut off.
pub(crate) fn give_way(d: &Daemon) -> Response {
    if !crate::asleep::is() {
        return crate::unary::failed("a person started this daemon already", fault::USAGE);
    }
    if !d.inner.door.shut_if_empty(|| !is_awake(d.engine())) {
        return crate::unary::failed("the project is in use", fault::IN_USE);
    }
    Response {
        ok: true,
        ..Response::default()
    }
}

/// Whether anything of the project runs, or starts.
fn is_awake(engine: &Engine) -> bool {
    engine.snapshot().iter().any(|i| is_up(i.state))
}

fn is_up(state: State) -> bool {
    state.running() || matches!(state, State::Booting | State::Crashing)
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
        is_up(i.state) && no_connection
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
        let first = Kept::begin(&run, How::Person);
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

        let back = Kept::begin(&run, How::Asleep);
        assert!(is_asleep(&run, std::process::id()));
        assert!(back.waits("worker") && !back.waits("db") && !back.waits("web"));
        let said = crate::lock(&back.now).said.clone();
        assert_eq!(said.off, ["db".to_owned()].into());
        assert_eq!(said.pinned, ["cache".to_owned()].into());
        // Nobody used it, and the computer restarts again.
        let again = Kept::begin(&run, How::Asleep);
        assert!(again.waits("worker"));

        // A person's own in its place has what was off and pinned.
        Kept::begin(&run, How::InItsPlace);
        assert!(!is_asleep(&run, std::process::id()));
        let now = Before::read(&run);
        assert!(now.off.contains("db") && now.pinned.contains("cache"));
        assert!(now.ran.is_empty());

        Kept::begin(&run, How::Person);
        assert_eq!(Before::read(&run), Before::default());
    }
}
