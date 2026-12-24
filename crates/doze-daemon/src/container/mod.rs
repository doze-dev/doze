//! A stack's `container` blocks, driven through the containers engine (docs/port/containers/stack-block.md).
//!
//! The engine owns the VM and its sleep; this daemon is one of its clients. At `doze up` each container is made
//! ready (its image pulled, its volumes and the container created, nothing started: [`engine::ensure`]). A wake
//! is a plan of one process, `doze __container` ([`run`]): it starts the container, carries its output into the
//! stack's log, and puts it to sleep in the engine when the stack stops the process, so it reads `asleep` there too
//! (`settle.rs` says when it is stopped instead). To the engine it is a process like
//! any other, so the reaper, the journal and "why awake" apply unchanged. When it is ready is the engine's to say (`ready.rs`). The engine is told the
//! container never sleeps on its own: this daemon decides, so two owners never fight. What the engine still does on
//! its own (a connection to the published port wakes a sleeper, another client starts it) the daemon follows and
//! takes up (`truth.rs`), and every sleep and off is checked in the engine afterwards.

#[cfg(all(test, unix))]
mod data_tests;
#[cfg(unix)]
pub mod engine;
#[cfg(not(unix))]
#[path = "engine_off.rs"]
pub mod engine;
pub mod first_start;
pub mod for_modules;
mod list;
#[cfg(unix)]
mod ready;
#[cfg(all(test, unix))]
mod ready_by_hand;
mod request;
#[cfg(unix)]
pub mod run;
#[cfg(not(unix))]
#[path = "run_off.rs"]
pub mod run;
mod settle;
#[cfg(all(test, unix))]
mod settle_tests;
#[cfg(all(test, unix))]
mod tests;
pub mod truth;
#[cfg(unix)]
mod truth_run;
#[cfg(all(test, unix))]
mod truth_run_tests;
pub mod usage;

use doze_config::model::{Container, Transport};
use doze_config::{Config, Instance};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner};
use doze_module_proto::msg::run::{Plan, Process, Ready, StopHow};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

pub use list::Containers;
pub use request::{BLOCK_LABEL, SPEC_LABEL, STACK_LABEL, TRUST_LABEL, Want};
pub use settle::{keep_off_stopped, stop_all_left};
pub use truth::{Asked, Seen};
#[cfg(unix)]
pub use truth_run::{after_verb, align, follow as follow_engine};

/// Where the containers engine's client does not build: nothing to follow.
#[cfg(not(unix))]
pub fn follow_engine(
    _engine: &doze_engine::Engine,
    _all: &Containers,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async {})
}

/// Where the containers engine's client does not build: nothing to align.
#[cfg(not(unix))]
pub async fn align(
    _engine: &doze_engine::Engine,
    _all: &[Arc<ContainerPlanner>],
    _block: &str,
    _fresh: bool,
) {
}

/// Where the containers engine's client does not build: no container runs, so a verb leaves none awake.
#[cfg(not(unix))]
pub async fn after_verb(
    _engine: &doze_engine::Engine,
    _all: &[Arc<ContainerPlanner>],
    _block: &str,
    _asked: Asked,
) -> Result<(), String> {
    Ok(())
}

/// The word the daemon runs a container's process with: `<this program> __container …`.
pub const ARG: &str = run::ARG;

/// How long a container is given to stop when its process is asked to (Docker's default).
pub const STOP_GRACE_SECS: u32 = 10;

/// Plans a `container` block: makes it ready if `up` has not yet, then one `doze __container` process.
#[derive(Debug)]
pub struct ContainerPlanner {
    want: Want,
    /// The engine's control socket.
    socket: PathBuf,
    /// doze's home, where the engine's install record says whether it was uninstalled on purpose.
    home: PathBuf,
    /// This program, which runs the container's process.
    program: PathBuf,
    /// What [`engine::ensure`] found or made, once it has.
    ready: Arc<Mutex<Option<engine::Prepared>>>,
    /// What its volumes were first filled with.
    first: first_start::FirstStart,
    /// What the engine has the container doing, as the daemon last heard it while following the engine (unknown when
    /// it is not): the one awake or asleep the stack says of it (`truth::shown`), and what is said of a late one.
    seen: Arc<watch::Sender<truth::Heard>>,
}

impl ContainerPlanner {
    /// The planner of container `i` of `cfg`; `None` for an instance that is no container.
    pub fn new(cfg: &Config, i: &Instance, program: PathBuf) -> Option<Self> {
        let c: &Container = i.container()?;
        Some(Self {
            want: Want::new(cfg, i, c),
            socket: engine::socket(std::path::Path::new(&cfg.home)),
            home: PathBuf::from(&cfg.home),
            program,
            first: first_start::FirstStart::of(cfg, &i.name),
            ready: Arc::new(Mutex::new(None)),
            seen: Arc::new(watch::Sender::default()),
        })
    }

    /// Its container's id, once it is made ready.
    pub(crate) fn id(&self) -> Option<String> {
        crate::lock(&self.ready).as_ref().map(|p| p.id.clone())
    }

    /// What it asks the engine for.
    pub fn want(&self) -> &Want {
        &self.want
    }

    /// Where the engine that has its container answers.
    pub(crate) fn socket(&self) -> &std::path::Path {
        &self.socket
    }

    /// What the engine has its container doing, as the daemon follows it.
    pub fn seen(&self) -> truth::Seen {
        self.seen.borrow().seen
    }

    /// What the engine says of its container, as the daemon follows it.
    pub fn said(&self) -> truth::Heard {
        self.seen.borrow().clone()
    }

    /// Hears what the engine says; `true` when it moved. (Only the follower hears it, and it runs where the engine's
    /// client builds.)
    #[cfg(unix)]
    pub(crate) fn heard(&self, now: impl Into<truth::Heard>) -> bool {
        let now = now.into();
        self.seen.send_if_modified(|held| {
            let moved = *held != now;
            *held = now;
            moved
        })
    }

    /// Makes the container ready (blocking: on a thread of its own). Once it is, later calls only ask whether it is still
    /// there: one that a person deleted is made again.
    pub fn prepare(&self) -> Result<engine::Prepared, String> {
        let mut held = crate::lock(&self.ready);
        if let Some(p) = held.as_ref()
            && !engine::is_gone(&self.socket, &p.id)
        {
            return Ok(p.clone());
        }
        if let Some(why) = self.uninstalled() {
            return Err(why);
        }
        let p = engine::ensure(&self.socket, &self.want, &self.first)?;
        *held = Some(p.clone());
        Ok(p)
    }

    /// The container gone from the engine, its volumes left (blocking). It waits for one that is being made ready, which
    /// would come after it otherwise.
    pub fn remove_there(&self) -> Result<(), String> {
        let mut held = crate::lock(&self.ready);
        engine::remove(&self.socket, &self.want.container)?;
        *held = None;
        Ok(())
    }

    /// While the containers engine is uninstalled on purpose (`doze containers uninstall`, `dzc uninstall`): why it
    /// cannot start, and the fix. Nothing is asked of the engine then (there is none to ask).
    pub fn uninstalled(&self) -> Option<String> {
        let gone = doze_containers_client::uninstalled::read(&self.home)?;
        let fix = "`doze containers install` puts it back";
        Some(match self.want.port {
            Some(_) => format!("{}: {fix}", gone.said()),
            // Nothing wakes one without a port: it starts again when asked.
            None => format!(
                "{}: {fix}, then `doze restart {}`",
                gone.said(),
                self.want.block
            ),
        })
    }

    fn planned(&self, p: &engine::Prepared) -> Planned {
        let backend = p
            .private_port
            .map(|port| format!("{}:{port}", doze_engine::process::PRIVATE_HOST))
            .unwrap_or_default();
        let process = Process {
            name: self.want.block.clone(),
            program: self.program.to_string_lossy().into_owned(),
            args: run::args(&self.socket, &self.want.container, STOP_GRACE_SECS),
            env: Default::default(),
            dir: None,
            after: Vec::new(),
            ready: self.ready_check(p),
            hooks: Vec::new(),
            stop: Some(StopHow::Terminate),
            // The container's own grace, and a little for the engine to answer.
            stop_grace_ms: Some((STOP_GRACE_SECS + 5) * 1000),
            notify: false,
        };
        Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint { backend },
            restart: None,
            // With a port doze fronts it and it sleeps after the stack's time; without one nothing could wake it,
            // so it stays on (as an app without a port), unless its own `sleep` says otherwise.
            supervised: p.private_port.is_none(),
            ready_within: self
                .want
                .ready_timeout
                .unwrap_or(doze_config::model::DEFAULT_READY_TIMEOUT),
        }
    }

    /// Its probe for an engine that does not say when a container is ready (`ready.rs` asks it first), against the
    /// private port the engine publishes it on; `log` reads the process's output, which is the container's. With a port and no probe: the port answering, unless it carries UDP only (nothing accepts a
    /// TCP check): then it is ready once it runs.
    fn ready_check(&self, p: &engine::Prepared) -> Option<Ready> {
        let at = |port: u16| format!("{}:{port}", doze_engine::process::PRIVATE_HOST);
        match (&self.want.ready, p.private_port) {
            (Some(r), _) if r.kind == "log" => Some(Ready::LogLine(regex_lite::escape(&r.arg))),
            (Some(r), Some(port)) if r.kind == "http" => {
                Some(Ready::Http(format!("http://{}{}", at(port), r.arg)))
            }
            (_, Some(_)) if self.want.protocol == Transport::Udp => None,
            (_, Some(port)) => Some(Ready::Tcp(at(port))),
            (_, None) => None,
        }
    }
}

impl Planner for ContainerPlanner {
    /// The containers engine uninstalled on purpose blocks it: failed with why, never counted as a failure in a row.
    fn blocked(&self) -> Option<String> {
        self.uninstalled()
    }

    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        Box::pin(async move {
            let me = ContainerPlanner {
                want: self.want.clone(),
                socket: self.socket.clone(),
                home: self.home.clone(),
                program: self.program.clone(),
                first: self.first.clone(),
                ready: self.ready.clone(),
                seen: self.seen.clone(),
            };
            let p = tokio::task::spawn_blocking(move || me.prepare())
                .await
                .map_err(|e| e.to_string())??;
            Ok(self.planned(&p))
        })
    }

    #[cfg(unix)]
    fn readiness(&self) -> Option<&dyn doze_engine::ready::Readiness> {
        Some(self)
    }

    fn endpoint(&self, _ctx: &PlanCtx) -> Option<Endpoint> {
        let held = crate::lock(&self.ready);
        let port = held.as_ref()?.private_port?;
        Some(Endpoint {
            backend: format!("{}:{port}", doze_engine::process::PRIVATE_HOST),
        })
    }
}

/// Makes every container ready in the background (`doze up`: pulls and creates, starts nothing). A wake meanwhile
/// waits for its own container's turn; one that fails here is said in the daemon's log and tried again at its wake.
pub fn prepare_all(all: &[Arc<ContainerPlanner>]) {
    for p in all {
        let p = p.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = p.prepare() {
                {
                    crate::say::say(format_args!("container {}: {e}", p.want.block));
                }
            }
        });
    }
}

impl crate::Daemon {
    /// The stack's container blocks, whose sleep and off it checks in the engine. Before [`crate::Daemon::serve`] and
    /// before it is cloned.
    #[must_use]
    pub fn with_containers(mut self, containers: Containers) -> crate::Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.containers = containers;
        }
        self
    }
}
