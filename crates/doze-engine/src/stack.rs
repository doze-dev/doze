//! A stack as the engine runs it: its services, what each needs, how each sleeps. This is the seam doze-config
//! fills from doze.hcl; until then stacks are built in code with [`crate::Engine::builder`].

use crate::process::ProcessSpec;
use doze_module_proto::msg::instance::Object;
use doze_module_proto::msg::run::Plan;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// A boxed future, for [`Planner`].
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One declared service.
#[derive(Debug, Clone)]
pub struct Service {
    pub name: String,
    pub kind: Kind,
    /// What must be up before it starts, in order.
    pub needs: Vec<Need>,
    /// The block's own `sleep`, which decides last.
    pub sleep: Sleep,
    /// Files whose change restarts it while it runs (`watch`); none: it is never restarted for a file.
    pub watch: Vec<crate::watch::Set>,
    /// How what is said of it is shown.
    pub shown: Shown,
}

/// What is shown of a text that may hold a secret of the service: a step's command, a failure that quotes one. What runs
/// is never this. By default a text is shown as it is.
#[derive(Clone, Default)]
pub struct Shown(Option<Arc<ShownBy>>);

type ShownBy = dyn Fn(String) -> String + Send + Sync;

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Shown(…)"
        } else {
            "Shown"
        })
    }
}

impl Shown {
    /// Every text of the service passes through `by` before it is journalled, kept as its failure or answered.
    pub fn by(by: impl Fn(String) -> String + Send + Sync + 'static) -> Shown {
        Shown(Some(Arc::new(by)))
    }

    /// `text` as it is shown.
    #[must_use]
    pub fn text(&self, text: String) -> String {
        match &self.0 {
            Some(by) => by(text),
            None => text,
        }
    }

    /// `err`, its words as they are shown.
    pub(crate) fn error(&self, err: crate::Error) -> crate::Error {
        match err {
            crate::Error::Failed(m) => crate::Error::Failed(self.text(m)),
            crate::Error::Timeout(m) => crate::Error::Timeout(self.text(m)),
            crate::Error::Outside(w) => {
                let why = self.text(w.why);
                crate::Error::Outside(crate::error::Wanting { why, ..w })
            }
            other => other,
        }
    }
}

impl Service {
    pub(crate) fn of(name: &str, kind: Kind) -> Service {
        Service {
            name: name.into(),
            kind,
            needs: Vec::new(),
            sleep: Sleep::Default,
            watch: Vec::new(),
            shown: Shown::default(),
        }
    }

    /// A process the engine runs itself (`app`, `service`).
    pub fn process(name: &str, spec: ProcessSpec) -> Service {
        Service::of(name, Kind::Process(Box::new(spec)))
    }

    /// An instance whose processes something else plans (a module, through the module pool).
    pub fn planned(name: &str, planner: Arc<dyn Planner>) -> Service {
        Service::of(name, Kind::Planned(planner))
    }

    /// A task: a command that runs to its end and records how it went (`task`).
    pub fn task(name: &str, spec: crate::tasks::TaskSpec) -> Service {
        Service::of(name, Kind::Task(Box::new(spec)))
    }

    /// Adds a need, woken to health first.
    pub fn needs(mut self, name: &str) -> Service {
        self.needs.push(Need {
            name: name.into(),
            when: When::Healthy,
        });
        self
    }

    /// Adds a need with its condition.
    pub fn needs_when(mut self, name: &str, when: When) -> Service {
        self.needs.push(Need {
            name: name.into(),
            when,
        });
        self
    }

    /// Restarts it (stop, then wake, cause `watch` naming the path) when a file `globs` match under `dir` changes.
    pub fn watch(mut self, dir: impl Into<std::path::PathBuf>, globs: &[&str]) -> Service {
        self.watch.push(crate::watch::Set {
            dir: dir.into(),
            globs: globs.iter().map(|g| (*g).to_string()).collect(),
        });
        self
    }

    /// Sets the block's `sleep`.
    pub fn sleep(mut self, sleep: Sleep) -> Service {
        self.sleep = sleep;
        self
    }
}

/// How a service runs.
#[derive(Debug, Clone)]
pub enum Kind {
    Process(Box<ProcessSpec>),
    Planned(Arc<dyn Planner>),
    Task(Box<crate::tasks::TaskSpec>),
    /// Used and not run: the engine has no state for it ([`crate::outside`]).
    Outside(Arc<dyn crate::outside::Outside>),
}

/// A need of a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub name: String,
    pub when: When,
}

/// How far a need is woken before the service that needs it starts (Go's `engine.Condition`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum When {
    /// Ready (its check passed, its `on_ready` ran).
    #[default]
    Healthy,
    /// Started (its `on_ready` is not waited for).
    Started,
    /// Not woken at all: its address is wired, and a connection wakes it.
    Lazy,
}

/// A block's `sleep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sleep {
    /// Not set: the kind decides.
    #[default]
    Default,
    /// `sleep = "never"`.
    Never,
    /// `sleep = "<duration>"`.
    After(Duration),
}

/// Where an instance is reached once running.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Endpoint {
    /// `127.0.0.1:<port>`, `unix:<path>`, or empty for a process with no port.
    pub backend: String,
}

/// What an instance is told when it is planned.
#[derive(Debug, Clone)]
pub struct PlanCtx {
    pub name: String,
    /// Its own data folder (`clusters/<name>`).
    pub data_dir: PathBuf,
    /// Its own runtime folder (`run/<name>`), for sockets.
    pub run_dir: PathBuf,
    /// The endpoints of what it needs, by name.
    pub needs: BTreeMap<String, Endpoint>,
}

/// What a [`Planner`] answers.
#[derive(Debug, Clone)]
pub struct Planned {
    pub plan: Plan,
    /// Where it is reached once ready.
    pub endpoint: Endpoint,
    /// Its restart policy, if it is supervised.
    pub restart: Option<crate::restart::Restart>,
    /// A long-lived process the engine watches (stays up by default), rather than a backend that sleeps.
    pub supervised: bool,
    /// How long its processes may take to be ready.
    pub ready_within: Duration,
}

/// Plans an instance's processes (the module pool; fixed plans in tests).
pub trait Planner: Send + Sync + Debug {
    fn plan<'a>(&'a self, ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>>;

    /// Whether its plan waits for something that is on its way (an image), which takes as long as the line needs: that
    /// time is not counted against the plan. Who fetches it ends one that stands still.
    fn fetches(&self) -> bool {
        false
    }

    /// Whether what it runs stays up when nobody uses it ([`Planned::supervised`]), said before it ever ran.
    fn supervised(&self) -> bool {
        false
    }

    /// Where the instance will be reached, said without starting it (its socket under `ctx.run_dir`, a declared
    /// address): a `Lazy` need is wired with this before it ever ran (Go computed it from the config). `None`: not
    /// known until it runs.
    fn endpoint(&self, ctx: &PlanCtx) -> Option<Endpoint> {
        let _ = ctx;
        None
    }

    /// Why it cannot start now, when something outside doze it needs is missing (the containers engine uninstalled on
    /// purpose): the reason and its fix. Asked before each start, so it is cheap: a few files
    /// read, and what is asked of another program only when the files already speak against the start. A blocked start
    /// is failed with these words but is not one more failure in a row: nothing ran, so there is nothing to brake.
    /// `None`: it may start.
    fn blocked(&self) -> Option<String> {
        None
    }

    /// What there is to do in it each time a start of it is over, before anybody who waits for it hears so and before a
    /// connection goes through (which data a shared container has looked at): once it is ready, and also when it runs on
    /// and is late ([`crate::ready::Late`]), and then again when it is ready after all. It bounds itself: the start waits for it. It has no failure to give: the instance runs
    /// whatever comes of it.
    fn before_serving(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    /// Who says when its processes are ready, when something outside this engine owns that (the containers engine).
    /// `None`: each process's own check.
    fn readiness(&self) -> Option<&dyn crate::ready::Readiness> {
        None
    }

    /// Who puts it to sleep when it has been idle for its time, when something outside this engine sees uses of it that this one does
    /// not (the containers engine: a command run in a container). `None`: this engine stops it.
    fn rest(&self) -> Option<&dyn crate::rest::Rest> {
        None
    }

    /// Its structural objects (roles, databases, queues), when its module manages any: what `sync` creates, updates
    /// and prunes (Go's `engine.Inventory` and `engine.Pruner`). `None`: it has none, and `sync` skips it.
    fn structure(&self) -> Option<&dyn Structure> {
        None
    }
}

/// The structural objects of a running instance (a module's `objects`, `converge` and `prune`). Each call is made with
/// the instance awake.
pub trait Structure: Send + Sync {
    /// What its declaration says it should have, in the order to create it.
    fn objects<'a>(&'a self, ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Vec<Object>, String>>;
    /// Creates what is missing and updates what changed.
    fn converge<'a>(&'a self, ctx: &'a PlanCtx) -> BoxFuture<'a, Result<(), String>>;
    /// Drops `removed`, in the order given (the reverse of how they were created).
    fn prune<'a>(
        &'a self,
        ctx: &'a PlanCtx,
        removed: &'a [Object],
    ) -> BoxFuture<'a, Result<(), String>>;
    /// What the declaration's structure is, as a hash: a start converges when it differs from the one the last
    /// converge in the data folder recorded (or none was recorded).
    fn fingerprint(&self) -> String {
        String::new()
    }
}

/// A whole stack.
#[derive(Debug, Clone)]
pub struct Stack {
    /// Its name (the project's).
    pub name: String,
    /// The file it came from, as errors name it (`doze.hcl`).
    pub config_name: String,
    /// The doze home: what the stack has with others is there (the containers engine and what is said of it).
    pub home: PathBuf,
    /// The project's state folder under the doze home (`projects/<slug>`): `clusters/`, `run/`, `logs/`.
    pub data_dir: PathBuf,
    /// The stack's idle time; `None`: only services with a time of their own sleep.
    pub idle_timeout: Option<Duration>,
    pub services: Vec<Service>,
    /// Everything declared, what is disabled too, which has no service: what a reset asks which tasks ran against data.
    pub nodes: BTreeMap<String, crate::tasks::Node>,
    /// doze's own variables for everything it runs (the CA bundle the daemon sets up: `DOZE_CA_FILE`,
    /// `SSL_CERT_FILE`…), added by [`crate::process::with_extra`]'s rule.
    pub extra_env: BTreeMap<String, String>,
    /// What the log store keeps per instance (doze.hcl's `log_runs`, `log_bytes`; zero: 5 runs, 10 MiB).
    pub log_limits: doze_logstore::Options,
    /// The applied state, `.doze/state.json` in the config's folder ([`crate::applied::state_file_in`]): task records, objects.
    pub state_file: PathBuf,
}

impl Stack {
    /// The data folder of one instance.
    pub fn cluster_dir(&self, name: &str) -> PathBuf {
        self.data_dir.join("clusters").join(name)
    }

    /// The stack's runtime folder (pidfiles, sockets, the journal).
    pub fn run_dir(&self) -> PathBuf {
        self.data_dir.join("run")
    }

    /// The log store's folder: `logs/<instance>/`.
    pub fn logs_dir(&self) -> PathBuf {
        doze_logstore::dir_of(&self.data_dir)
    }

    /// The journal: `run/journal.jsonl` (Go's path; `doze why` reads it there).
    pub fn journal_path(&self) -> PathBuf {
        self.run_dir().join("journal.jsonl")
    }

    /// Looks a service up by name.
    pub fn service(&self, name: &str) -> Option<&Service> {
        self.services.iter().find(|s| s.name == name)
    }
}
