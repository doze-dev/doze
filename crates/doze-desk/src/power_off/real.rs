//! What doze runs on this machine, asked to stop before it powers off ([`Machine`]).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use doze_daemon::state_folder::{self, Runs};
use doze_daemon::stopping;

use super::{Machine, Part, Stack};
use crate::Hub;
use crate::act::{Cli, StackAction};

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
    fn stacks(&self) -> Vec<Stack> {
        doze_projects::running(self.hub.home())
            .into_iter()
            .filter(|r| !state_folder::shared_by_projects(r.key.dir()))
            .map(|r| {
                let record = doze_projects::load(r.key.dir()).ok().flatten();
                let config = record.as_ref().map(|p| Path::new(&p.config));
                let folder = config.and_then(Path::parent).filter(|f| f.is_dir());
                let named = record.as_ref().map(|p| p.name.clone());
                let of_dir = || {
                    let dir = r.key.dir().file_name().unwrap_or_default();
                    dir.to_string_lossy().into_owned()
                };
                Stack {
                    folder: folder.map(Path::to_owned),
                    name: named.filter(|n| !n.is_empty()).unwrap_or_else(of_dir),
                    key: r.key,
                }
            })
            .collect()
    }

    fn ask(&self, part: &Part) {
        match part {
            Part::Stack(s) => {
                let (s, cli) = (s.clone(), self.cli.clone());
                apart(move || down(&s, cli.as_ref()));
            }
            Part::Shared => {
                let key = doze_projects::shared::key(self.hub.home());
                if let Some(pid) = state_folder::identify(key.dir()) {
                    let _ = doze_os::process::terminate(pid);
                }
            }
            Part::Engine => {
                let (hub, done) = (self.hub.clone(), Arc::clone(&self.engine_done));
                apart(move || {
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

/// On a thread of its own: nobody waits for it, and the app may be gone before it is over.
fn apart(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("power-off".into())
        .spawn(f);
}

/// `doze down` in its folder, which writes down what was awake before it stops anything. When that cannot be done (the
/// folder is gone, a `doze up` is at work on it) its daemon is asked itself.
fn down(s: &Stack, cli: Option<&Cli>) {
    if let (Some(cli), Some(folder)) = (cli, &s.folder)
        && cli
            .stack(&StackAction::Down, (&s.name, folder), &mut Vec::new())
            .is_ok()
    {
        return;
    }
    if let Runs::Daemon { pid, mark } = state_folder::runs(s.key.dir()) {
        let _ = state_folder::stop(s.key.dir(), (pid, &mark), &mut |_| {});
    }
}
