//! What doze runs on this machine, asked to stop before it powers off ([`Machine`]).
#![allow(
    clippy::disallowed_methods,
    reason = "each question is asked on a thread of its own"
)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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
}

impl Real {
    pub fn new(hub: Hub, cli: Option<Cli>) -> Real {
        Real {
            hub,
            cli,
            engine_done: Arc::default(),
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
                if !apart(move || down(&s, cli.as_ref())) {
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
            Part::Stack(s) => gone(s.key.dir()),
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

/// `doze down` in its folder, which writes down what was awake before it stops anything. When that cannot be done (the
/// folder is gone or on a disk that does not answer, a `doze up` is at work on it) its daemon is asked itself.
fn down(s: &Stack, cli: Option<&Cli>) {
    if let (Some(cli), Some(folder)) = (cli, &s.folder)
        && cli
            .stack(
                &StackAction::Down,
                (&s.name, folder, &s.key),
                &mut Vec::new(),
            )
            .is_ok()
    {
        return;
    }
    if let Runs::Daemon { pid, mark } = state_folder::runs(s.key.dir()) {
        let _ = state_folder::stop(s.key.dir(), (pid, &mark), &mut |_| {});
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
