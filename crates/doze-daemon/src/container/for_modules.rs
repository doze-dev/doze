//! The built-in engine for a module that asks for one (`caps::CONTAINERS`, module protocol minor 4;
//! docs/port/modules/containers-and-names.md): [`BuiltIn`] is doze-engine's [`ContainerHost`] over the engine's control
//! protocol (`doze-containers-client`). The engine is found the first time a start asks, never when the stack starts:
//! connecting starts its daemon if need be, `engine.status` wakes nothing, and the module is handed the engine's
//! Docker socket in the same run directory. With none (uninstalled on purpose, not installed, not answering, a system
//! without it) the module gets nothing and finds an engine itself; why is said once in the daemon's log.
//!
//! Stopping and removing go through the engine's API, to the containers labelled `dev.doze.owner=<owner>` and no
//! others.

use doze_engine::modules::ContainerHost;
use doze_engine::stack::BoxFuture;
use doze_module_proto::msg::instance::Address;
use std::path::PathBuf;
use std::sync::Mutex;

/// The built-in engine under doze's home.
#[derive(Debug)]
pub struct BuiltIn {
    home: PathBuf,
    /// Where it was found (found once, kept for the daemon's life).
    found: Mutex<Option<Address>>,
    /// The last reason there was none, said once until it changes.
    said: Mutex<Option<String>>,
}

impl BuiltIn {
    /// The engine under doze's home `home`.
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            found: Mutex::new(None),
            said: Mutex::new(None),
        }
    }

    fn say_once(&self, why: String) {
        let mut said = crate::lock(&self.said);
        if said.as_deref() != Some(why.as_str()) {
            #[allow(clippy::print_stderr)] // WHY: the daemon's log is its stderr
            {
                eprintln!(
                    "doze daemon: no container engine to hand a module ({why}); it looks for one itself"
                );
            }
            *said = Some(why);
        }
    }

    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(PathBuf) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let home = self.home.clone();
        tokio::task::spawn_blocking(move || f(home))
            .await
            .map_err(|e| e.to_string())?
    }
}

impl ContainerHost for BuiltIn {
    fn locate(&self) -> BoxFuture<'_, Option<Address>> {
        Box::pin(async move {
            if let Some(a) = crate::lock(&self.found).clone() {
                return Some(a);
            }
            match self.blocking(|home| imp::locate(&home)).await {
                Ok(a) => {
                    *crate::lock(&self.found) = Some(a.clone());
                    *crate::lock(&self.said) = None;
                    Some(a)
                }
                Err(why) => {
                    self.say_once(why);
                    None
                }
            }
        })
    }

    fn stop_owned<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, Result<usize, String>> {
        let owner = owner.to_owned();
        Box::pin(self.blocking(move |home| imp::each_owned(&home, &owner, imp::Do::Stop)))
    }

    fn remove_owned<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, Result<usize, String>> {
        let owner = owner.to_owned();
        Box::pin(self.blocking(move |home| imp::each_owned(&home, &owner, imp::Do::Remove)))
    }
}

#[cfg(unix)]
mod imp {
    use super::super::engine::{connect, said, socket};
    use doze_containers_client::Client;
    use doze_containers_proto::ErrorCode;
    use doze_containers_proto::control::{Answer, ContainerPhase, ContainerView, Op};
    use doze_module_proto::msg::instance::{Address, OWNER_LABEL};
    use std::path::Path;

    /// What is done to each owned container.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Do {
        Stop,
        Remove,
    }

    /// The engine's Docker socket, once its control socket answers `engine.status` (which wakes no VM).
    pub(super) fn locate(home: &Path) -> Result<Address, String> {
        if let Some(gone) = doze_containers_client::uninstalled::read(home) {
            return Err(gone.said());
        }
        let control = socket(home);
        let mut c = connect(&control)?;
        match c.call(Op::EngineStatus) {
            Ok(Answer::Engine(_)) => {}
            Ok(_) => return Err("the engine answered engine.status with something else".into()),
            Err(f) => return Err(said("asking the containers engine how it is", &f)),
        }
        let docker = control.with_file_name(doze_containers_client::dirs::DOCKER_SOCKET);
        Ok(Address::Unix(docker.to_string_lossy().into_owned()))
    }

    /// Stops or removes every container labelled `dev.doze.owner=<owner>`; how many. With no engine there is nothing
    /// of the owner's to touch.
    pub(super) fn each_owned(home: &Path, owner: &str, what: Do) -> Result<usize, String> {
        if doze_containers_client::uninstalled::read(home).is_some() {
            return Ok(0);
        }
        let mut c = match Client::connect_as(
            &socket(home),
            super::super::engine::CLIENT,
            env!("CARGO_PKG_VERSION"),
        ) {
            Ok(c) => c,
            Err(doze_containers_client::ConnectError::NoEngine { .. }) => return Ok(0),
            Err(e) => return Err(format!("the containers engine: {e}")),
        };
        let mut done = 0;
        for v in owned(&mut c, owner)? {
            if act(&mut c, &v, what)? {
                done += 1;
            }
        }
        Ok(done)
    }

    /// The containers carrying the owner's label.
    fn owned(c: &mut Client, owner: &str) -> Result<Vec<ContainerView>, String> {
        match c.call(Op::ContainerList) {
            Ok(Answer::Containers(all)) => {
                Ok(all.into_iter().filter(|v| is_owned(v, owner)).collect())
            }
            Ok(_) => Err("the engine answered container.list with something else".into()),
            Err(f) => Err(said("listing containers", &f)),
        }
    }

    pub(super) fn is_owned(v: &ContainerView, owner: &str) -> bool {
        !owner.is_empty() && v.request.labels.get(OWNER_LABEL).map(String::as_str) == Some(owner)
    }

    /// Whether it did something: a stop of one not running is nothing; one gone meanwhile is nothing.
    fn act(c: &mut Client, v: &ContainerView, what: Do) -> Result<bool, String> {
        let op = match what {
            Do::Stop if matches!(v.phase, ContainerPhase::Exited | ContainerPhase::Created) => {
                return Ok(false);
            }
            Do::Stop => Op::ContainerStop {
                container: v.id.clone(),
                grace_secs: None,
            },
            Do::Remove => Op::ContainerRemove {
                container: v.id.clone(),
                force: true,
                volumes: true,
            },
        };
        match c.call(op) {
            Ok(_) => Ok(true),
            Err(f) if matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => Ok(false),
            Err(f) => Err(said(&format!("container {}", v.name), &f)),
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use doze_module_proto::msg::instance::Address;
    use std::path::Path;

    /// What is done to each owned container.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Do {
        Stop,
        Remove,
    }

    pub(super) fn locate(_home: &Path) -> Result<Address, String> {
        Err("this system has no built-in containers engine".into())
    }

    pub(super) fn each_owned(_home: &Path, _owner: &str, _what: Do) -> Result<usize, String> {
        Ok(0)
    }
}

/// While the daemon runs: each module instance that was handed the engine has its containers stopped when it stops
/// (asleep or given up on), so none outlives it. A reader that falls behind skips what it missed; the daemon's end
/// stops them all anyway ([`stop_all`]).
pub fn stop_with_instances(d: &crate::Daemon) -> tokio::task::JoinHandle<()> {
    use doze_engine::events::Kind;
    use tokio::sync::broadcast::error::RecvError;
    let mut events = d.engine().events();
    let d = d.clone();
    tokio::spawn(async move {
        loop {
            let ev = match events.recv().await {
                Ok(ev) => ev,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            };
            if matches!(ev.kind, Kind::Sleep | Kind::GiveUp)
                && let Some(mi) = d.module(&ev.instance)
            {
                stop_one(&mi).await;
            }
        }
    })
}

/// At the daemon's end, once nothing of the stack runs: every module instance's containers are stopped.
pub async fn stop_all(d: &crate::Daemon, watching: tokio::task::JoinHandle<()>) {
    watching.abort();
    for mi in d.modules() {
        stop_one(&mi).await;
    }
}

pub(crate) async fn stop_one(mi: &doze_engine::modules::ModuleInstance) {
    let Some(owner) = mi.containers_owner().map(str::to_owned) else {
        return;
    };
    if let Err(e) = mi.stop_containers().await {
        #[allow(clippy::print_stderr)] // WHY: the daemon's log is its stderr
        {
            eprintln!("doze daemon: stopping the containers of {owner}: {e}");
        }
    }
}

/// Its data is being removed (`reset`, a remove with its data): so are the containers it owns, on the built-in
/// engine. Said in the daemon's log when the engine refuses; the data goes either way.
pub async fn remove_owned_by(mi: Option<std::sync::Arc<doze_engine::modules::ModuleInstance>>) {
    let Some(mi) = mi else { return };
    let Some(owner) = mi.containers_owner().map(str::to_owned) else {
        return;
    };
    if let Err(e) = mi.remove_containers().await {
        #[allow(clippy::print_stderr)] // WHY: the daemon's log is its stderr
        {
            eprintln!("doze daemon: removing the containers of {owner}: {e}");
        }
    }
}

#[cfg(all(test, unix))]
#[path = "for_modules_tests.rs"]
mod tests;
