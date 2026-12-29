//! What doze runs on this machine, asked to stop before it powers off ([`Machine`]).
#![allow(
    clippy::disallowed_methods,
    reason = "each question is asked on a thread of its own"
)]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use doze_daemon::state_folder::{self, Runs};
use doze_daemon::stopping;

use super::{Machine, Part, Stack};
use crate::act::{Cli, StackAction};
use crate::{Hub, StackKey};

/// The stacks, the shared containers and the engine of the hub's doze home.
#[derive(Debug)]
pub struct Real {
    hub: Hub,
    /// The doze that `doze down` is asked of; without one a stack's daemon is asked itself.
    cli: Option<Cli>,
    /// What was asked of the engine is over.
    engine_done: Arc<AtomicBool>,
    /// The stops of stacks that are not over, or did not end well: something of those still runs, daemon or not.
    stopping: Arc<Mutex<BTreeSet<StackKey>>>,
    /// Nobody waits any more: the system went on, or another wait began.
    over: Arc<AtomicBool>,
}

impl Drop for Real {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
    }
}

impl Real {
    pub fn new(hub: Hub, cli: Option<Cli>) -> Real {
        Real {
            hub,
            cli,
            engine_done: Arc::default(),
            stopping: Arc::default(),
            over: Arc::default(),
        }
    }
}

impl Machine for Real {
    fn stacks(&self) -> Option<Vec<Stack>> {
        let home = self.hub.home();
        let mut keys: Vec<StackKey> = doze_projects::running(home)
            .into_iter()
            .map(|r| r.key)
            .collect();
        // One that starts has no socket yet, and holds the lock of its folder.
        for p in doze_projects::list(home) {
            let key = StackKey::new(p.dir());
            if !keys.contains(&key) && state_folder::runs(key.dir()) != Runs::Nothing {
                keys.push(key);
            }
        }
        let running = keys
            .into_iter()
            .filter(|key| !state_folder::shared_by_projects(key.dir()))
            .map(|key| {
                let record = doze_projects::load(key.dir()).ok().flatten();
                let config = record.as_ref().map(|p| Path::new(&p.config));
                let folder = config.and_then(Path::parent);
                let named = record.as_ref().map(|p| p.name.clone());
                let of_dir = || {
                    let dir = key.dir().file_name().unwrap_or_default();
                    dir.to_string_lossy().into_owned()
                };
                Stack {
                    folder: folder.map(Path::to_owned),
                    name: named.filter(|n| !n.is_empty()).unwrap_or_else(of_dir),
                    key,
                }
            });
        Some(running.collect())
    }

    fn ask(&self, part: &Part) {
        match part {
            Part::Stack(s) => {
                let (s, cli) = (s.clone(), self.cli.clone());
                let key = s.key.clone();
                let _ = apart(move || {
                    std::thread::sleep(BEGINS_WITHIN);
                    unless_asked(&key);
                });
                let later = s.key.clone();
                let (theirs, ours) = (Arc::clone(&self.stopping), Arc::clone(&self.stopping));
                let over = Arc::clone(&self.over);
                kept(&ours).insert(later.clone());
                if !apart(move || down_until_done(&s, cli.as_ref(), &theirs, &over)) {
                    kept(&ours).remove(&later);
                    unless_asked(&later);
                }
            }
            Part::Shared => {
                let key = doze_projects::shared::key(self.hub.home());
                if let Some(pid) = state_folder::identify(key.dir()) {
                    let _ = stopping::ask(key.dir(), pid);
                }
            }
            Part::Engine => {
                let (hub, done) = (self.hub.clone(), Arc::clone(&self.engine_done));
                let _ = apart(move || {
                    hub.engine_power_off();
                    done.store(true, Ordering::SeqCst);
                });
            }
        }
    }

    fn ended(&self, part: &Part) -> bool {
        let gone = |dir: &Path| state_folder::runs(dir) == Runs::Nothing;
        match part {
            Part::Stack(s) => gone(s.key.dir()) && !kept(&self.stopping).contains(&s.key),
            Part::Shared => gone(doze_projects::shared::key(self.hub.home()).dir()),
            Part::Engine => self.engine_done.load(Ordering::SeqCst) || !self.hub.engine_runs(),
        }
    }

    fn waits_for(&self, part: &Part) -> Vec<String> {
        let of = |dir: &Path| {
            let pid = state_folder::identify(dir)?;
            stopping::waits_for(dir, pid)
        };
        match part {
            Part::Stack(s) => of(s.key.dir()),
            Part::Shared => of(doze_projects::shared::key(self.hub.home()).dir()),
            Part::Engine => None,
        }
        .unwrap_or_default()
    }
}

/// On a thread of its own, when there is one to be had: nobody waits for it, and the app may be gone before it is over.
pub(super) fn apart(f: impl FnOnce() + Send + 'static) -> bool {
    crate::apart::start("power-off", f)
}

type Stopping = Mutex<BTreeSet<StackKey>>;

fn kept(stopping: &Stopping) -> MutexGuard<'_, BTreeSet<StackKey>> {
    stopping.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long after a stop that did not end well it is tried again.
const AGAIN: Duration = Duration::from_secs(2);

/// Stops `s`, again and again while something of it still runs or cannot be seen, for as long as the system waits.
/// Not once this wait is `over`, or the stack was started again.
fn down_until_done(s: &Stack, cli: Option<&Cli>, stopping: &Stopping, over: &AtomicBool) {
    let began = Instant::now();
    while !down(s, cli) {
        let left = state_folder::runs(s.key.dir());
        std::thread::sleep(AGAIN);
        // Of a logout that somebody stopped nobody may know; but what was started since is not this one's to stop.
        let started = {
            let runs = state_folder::runs(s.key.dir());
            left != Runs::Somebody && runs != Runs::Nothing && runs != left
        };
        if started || over.load(Ordering::SeqCst) || began.elapsed() > super::LIMIT {
            return;
        }
    }
    kept(stopping).remove(&s.key);
}

/// `doze down` for it, which writes down what was awake before it stops anything. When that cannot be done (the
/// folder is gone or on a disk that does not answer, a `doze up` is at work on it) its daemon is asked itself. Whether nothing of it runs any more, as far as anybody can see.
fn down(s: &Stack, cli: Option<&Cli>) -> bool {
    if let (Some(cli), Some(folder)) = (cli, &s.folder)
        && cli
            .stack(
                &StackAction::Down,
                (&s.name, folder, &s.key),
                &mut Vec::new(),
            )
            .is_ok()
    {
        return true;
    }
    let dir = s.key.dir();
    match state_folder::runs(dir) {
        Runs::Daemon { pid, mark } => {
            state_folder::stop(dir, (pid, &mark), &mut |_| {}).is_ok_and(|left| left.is_empty())
        }
        Runs::Somebody => false,
        // What `doze down` said still runs may be a container, which no record here names.
        Runs::Nothing => cli.is_none() && state_folder::recorded(dir).is_empty(),
    }
}

/// `doze down` waits for a `doze up` or a `doze run` that boots the stack, for as long as that takes. So a daemon that nobody
/// asked by now is asked itself. What was awake is then written down by the `doze down` that waits, or not at all: the data
/// comes first.
const BEGINS_WITHIN: Duration = Duration::from_secs(3);

fn unless_asked(key: &StackKey) {
    if let Some(pid) = state_folder::identify(key.dir()) {
        let _ = stopping::ask(key.dir(), pid);
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A home whose `doze down` says that something still runs, for as long as there is a file `runs`.
    struct Leaves(tempfile::TempDir);

    impl Leaves {
        fn new() -> Leaves {
            let l = Leaves(tempfile::tempdir().unwrap());
            std::fs::create_dir(l.at("shop")).unwrap();
            std::fs::write(l.at("runs"), "").unwrap();
            let script = "#!/bin/sh\necho x >> \"$DOZE_HOME/calls\"\n[ -e \"$DOZE_HOME/runs\" ] || { echo '{\"ok\":true}'; exit 0; }\necho '{\"ok\":false,\"error\":{\"code\":\"x\",\"message\":\"db still runs\",\"exit\":1}}'\nexit 1\n";
            doze_os::fs::write_script(&l.at("doze"), script).unwrap();
            l
        }

        fn at(&self, name: &str) -> std::path::PathBuf {
            self.0.path().join(name)
        }

        fn real(&self) -> Real {
            let cli = Cli {
                program: self.at("doze"),
                home: self.0.path().to_owned(),
            };
            Real::new(Hub::start(crate::Options::new(self.0.path())), Some(cli))
        }

        fn stack(&self) -> Stack {
            Stack {
                key: StackKey::for_config(self.0.path(), &self.at("shop/doze.hcl")),
                name: "shop".into(),
                folder: Some(self.at("shop")),
            }
        }

        fn calls(&self) -> usize {
            let said = std::fs::read_to_string(self.at("calls")).unwrap_or_default();
            said.lines().count()
        }
    }

    fn until(what: &str, ok: &dyn Fn() -> bool) {
        let began = Instant::now();
        while !ok() {
            assert!(began.elapsed() < Duration::from_secs(20), "never: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A `doze down` that says something still runs: the stack is not over, though no daemon is there, until one says so.
    #[test]
    fn a_stack_of_which_something_still_runs_is_not_over() {
        let home = Leaves::new();
        let real = home.real();
        let part = Part::Stack(home.stack());
        real.ask(&part);
        until("asked again", &|| {
            assert!(!real.ended(&part), "db still runs");
            home.calls() >= 2
        });
        std::fs::remove_file(home.at("runs")).unwrap();
        until("it is over", &|| real.ended(&part));
    }

    /// Somebody stopped the logout: what was asked again and again to stop is not asked any more.
    #[test]
    fn a_wait_that_is_over_stops_nothing_more() {
        let home = Leaves::new();
        let real = home.real();
        real.ask(&Part::Stack(home.stack()));
        until("asked once", &|| home.calls() == 1);
        drop(real);
        std::thread::sleep(AGAIN + Duration::from_secs(1));
        assert_eq!(home.calls(), 1);
    }

    /// Nor is a stack that was started again since, though nobody said that the logout is off.
    #[test]
    fn a_stack_started_again_is_not_stopped() {
        let home = Leaves::new();
        let (real, stack) = (home.real(), home.stack());
        real.ask(&Part::Stack(stack.clone()));
        until("asked once", &|| home.calls() == 1);
        std::thread::sleep(Duration::from_millis(500));
        let run = stack.key.dir().join("run");
        std::fs::create_dir_all(&run).unwrap();
        let lock = std::fs::File::create(run.join("doze.daemon.lock")).unwrap();
        lock.lock().unwrap();
        assert_ne!(state_folder::runs(stack.key.dir()), Runs::Nothing);
        std::thread::sleep(AGAIN + Duration::from_secs(1));
        assert_eq!(home.calls(), 1);
    }
}
