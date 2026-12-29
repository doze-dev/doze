//! What a loaded doze.hcl is: the typed stack, as Go's `config.Config` holds it.

use doze_hcl::Value;
use std::collections::BTreeMap;
use std::time::Duration;

pub use crate::model_container::{
    Container, ContainerDecl, ContainerPort, Mount, UnsetMount, Volume,
};
pub use crate::shared_settings::SharedContainer;
pub use doze_module_proto::msg::instance::Transport;

/// The default client-facing address (Go's `DefaultListen`).
pub const DEFAULT_LISTEN: &str = "127.0.0.1:6432";
/// How long an instance sits idle before it sleeps, unless the stack says otherwise.
pub const DEFAULT_IDLE: Duration = Duration::from_secs(120);
/// How long a command gets to become ready when nothing says.
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(60);
/// The engine every `app`, `service` and `task` runs on.
pub const COMMAND_ENGINE: &str = "process";

/// The five nouns of a stack. A reference is always `<kind>.<name>.<attribute>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Module,
    App,
    Service,
    Task,
    /// An image the containers engine runs (`container "x" { image = … }`); Go had no such block.
    Container,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Module,
        Kind::App,
        Kind::Service,
        Kind::Task,
        Kind::Container,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Module => "module",
            Kind::App => "app",
            Kind::Service => "service",
            Kind::Task => "task",
            Kind::Container => "container",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// "an app", "a module".
    pub fn article(self) -> String {
        match self {
            Kind::App => "an app".into(),
            k => format!("a {}", k.as_str()),
        }
    }
}

/// A block's header as written: `module kafka "events"`, `app "api"`.
pub fn title(kind: Kind, ty: &str, name: &str) -> String {
    let q = doze_hcl::value::quote::go_quote(name);
    match kind {
        Kind::Module => format!("module {ty} {q}"),
        k => format!("{} {q}", k.as_str()),
    }
}

/// A reference to a declared block: `task.migrate`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ref {
    pub kind: Kind,
    pub name: String,
}

impl std::fmt::Display for Ref {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.kind.as_str(), self.name)
    }
}

/// How far a dependency is woken before what needs it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Condition {
    #[default]
    Healthy,
    Started,
    Lazy,
}

impl Condition {
    pub fn as_str(self) -> &'static str {
        match self {
            Condition::Healthy => "healthy",
            Condition::Started => "started",
            Condition::Lazy => "lazy",
        }
    }
}

/// One dependency of an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    pub condition: Condition,
}

/// A decoded `sleep`: unset, `"never"`, or a duration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Sleep {
    pub set: bool,
    pub never: bool,
    pub after: Duration,
}

/// A decoded `ready = …` probe. `arg` is the path, the text or the command; empty for tcp.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Probe {
    pub kind: String,
    pub arg: String,
}

impl Probe {
    /// Whether the probe can only run against a declared port.
    pub fn needs_port(&self) -> bool {
        self.kind == "tcp" || self.kind == "http"
    }
}

/// A command's restart policy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Restart {
    pub policy: String,
    pub backoff: Duration,
    pub max_retries: i64,
}

/// What an `app`, `service` or `task` runs: the command engine's config (Go's `process.Config`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Command {
    /// Absolute working directory.
    pub dir: String,
    pub run: String,
    pub env: BTreeMap<String, String>,
    /// Absolute, empty if none.
    pub env_file: String,
    pub setup: Vec<String>,
    pub on_ready: Vec<String>,
    pub stop: Vec<String>,
    pub ready: Option<Probe>,
    pub ready_timeout: Duration,
    /// How long it gets to stop once it is asked; `None`: the engine's default for a command.
    pub stop_timeout: Option<Duration>,
    pub restart: Restart,
    pub sleep: Sleep,
    pub console: String,
    pub watch: Vec<String>,
    pub direct: bool,
    /// By platform (`mac`, `mac_intel`, `linux`, `linux_arm`), or the single key "" for all.
    pub download: BTreeMap<String, String>,
    /// The block set `dir` itself (if not, a download is where it runs).
    pub dir_set: bool,
    pub service: bool,
    pub task: bool,
    pub inputs: Vec<String>,
    /// A task's `outputs`: paths it makes; one missing makes it run again.
    pub outputs: Vec<String>,
    pub manual: bool,
    /// The block's `port`: doze holds it and gives the command a private `$PORT`, unless `direct`.
    pub declared_port: u16,
}

impl Command {
    /// doze fronts it: it declares a port and has not opted out with `direct`.
    pub fn proxied(&self) -> bool {
        self.declared_port > 0 && !self.direct
    }
}

/// A module block's own arguments and nested blocks, evaluated as written: what its module reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModuleBody {
    pub attrs: BTreeMap<String, Value>,
    pub blocks: Vec<ModuleBlock>,
}

/// A nested block of a module body.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleBlock {
    pub ty: String,
    pub labels: Vec<String>,
    pub body: ModuleBody,
}

/// What an instance runs with.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Spec {
    /// Not decoded: a module in the shape pass.
    #[default]
    None,
    Command(Box<Command>),
    Module(ModuleBody),
    Container(Box<Container>),
    /// A container projects share (`shared = true`): doze runs it for all of them, and this stack nothing.
    Shared(Box<SharedContainer>),
}

/// One declared instance: a module, an app, a service, a task or a container.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Instance {
    pub kind: Option<Kind>,
    /// The engine type: the module's, or [`COMMAND_ENGINE`].
    pub ty: String,
    pub name: String,
    /// "16", "16.14", or "builtin" for a versionless engine.
    pub version: String,
    /// A full address override (`host:port`, `unix:/path`).
    pub listen: String,
    pub port: u16,
    /// What `port` carries: an app's, a service's or a container's `protocol` (a module's listeners say their own).
    pub protocol: Transport,
    /// A container's ports beside `port`, in the file's order.
    pub ports: Vec<ContainerPort>,
    pub domains: Vec<String>,
    pub cert: String,
    pub key: String,
    pub spec: Spec,
    /// Declaration order.
    pub index: usize,
    pub deps: Vec<Dependency>,
    pub enabled: bool,
    pub after: Vec<Ref>,
    pub refs: Vec<Ref>,
    /// What the file says where it refers to each of `refs` and `after` (`quotes`): the Grid's tooltips.
    pub quotes: crate::quotes::Quotes,
    /// A module block's own `sleep` (an app's is in its command).
    pub sleep: Sleep,
    /// A container's or a service's `url`: how a client reaches it, as the template the block writes
    /// ([`crate::url`]). Empty: the block has none. Whoever knows its address fills it in ([`crate::url::at`]).
    pub url: String,
    /// A module block's `routes = false`.
    pub no_routes: bool,
    /// A module instance one of whose listeners hands its address back to clients (module protocol minor 5).
    pub hands_back: bool,
    /// The directory of the file the block is declared in, absolute: a relative path in a module's block is
    /// relative to it (Go's `baseDir`; protocol's `Instance.dir`).
    pub dir: String,
    /// The shape pass only: a module block's own body as a canonical text (`module_body::print`), so its fingerprint
    /// sees an edit inside the block; the full load has the body itself in `spec`. Empty otherwise.
    pub body_print: String,
    /// The shape pass only: the named blocks in a module block's own body (`bucket receipts`).
    pub body_blocks: Vec<String>,
    /// What is shown of the block's texts that hold a secret: its command, its image, its `url`.
    pub shown: crate::shown::Shown,
}

impl Instance {
    pub fn kind(&self) -> Kind {
        self.kind.unwrap_or(if self.ty == COMMAND_ENGINE {
            Kind::App
        } else {
            Kind::Module
        })
    }

    /// What the block runs, to be shown: its command line or its image, a secret in it as doze.hcl writes it. Empty for a
    /// module.
    #[must_use]
    pub fn run_shown(&self) -> String {
        let run = match &self.spec {
            Spec::Command(c) => &c.run,
            Spec::Container(c) => &c.image,
            Spec::Shared(s) => return self.shown.owned(s.settings.image().to_owned()),
            Spec::None | Spec::Module(_) => return String::new(),
        };
        self.shown.text(run).into_owned()
    }

    /// The block's `url` for a client at `address`, to be shown: a secret in it as doze.hcl writes it. `None` when it
    /// has none, and is shown as it is.
    #[must_use]
    pub fn url_shown(&self, address: &str) -> Option<String> {
        match self.shown.text(&self.url) {
            std::borrow::Cow::Owned(written) => Some(crate::url::at(&written, address)),
            std::borrow::Cow::Borrowed(_) => None,
        }
    }

    /// [`Self::url_shown`] of its port `p`.
    #[must_use]
    pub fn port_url_shown(&self, p: &ContainerPort, address: &str) -> Option<String> {
        match self.shown.text(&p.url) {
            std::borrow::Cow::Owned(written) => Some(crate::url::at(&written, address)),
            std::borrow::Cow::Borrowed(_) => None,
        }
    }

    /// The block header as written.
    pub fn title(&self) -> String {
        title(self.kind(), &self.ty, &self.name)
    }

    /// An app that takes its own port, with doze nowhere between. Whoever is at that port while doze does not run it is
    /// nearly always the person, who has it open by hand: it is no stranger's address, and stops nothing.
    pub fn is_direct_app(&self) -> bool {
        self.kind() == Kind::App && self.command().is_some_and(|c| c.direct)
    }

    pub fn command(&self) -> Option<&Command> {
        match &self.spec {
            Spec::Command(c) => Some(c),
            _ => None,
        }
    }

    pub fn container(&self) -> Option<&Container> {
        match &self.spec {
            Spec::Container(c) => Some(c),
            _ => None,
        }
    }

    /// The `env_file` of a container, one that projects share included; `None`: it has none, or is no container.
    pub fn container_env_file(&self) -> Option<&str> {
        let file = match &self.spec {
            Spec::Container(c) => &c.env_file,
            Spec::Shared(s) => &s.env_file,
            _ => return None,
        };
        (!file.is_empty()).then_some(file.as_str())
    }

    /// The shared container it is, as this project asks for it; `None` for anything this stack has of its own.
    pub fn shared(&self) -> Option<&SharedContainer> {
        match &self.spec {
            Spec::Shared(s) => Some(s),
            _ => None,
        }
    }
}

/// A `service` block as written, for what an instance cannot say (its downloads, its own restart).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServiceDecl {
    pub name: String,
    pub run: String,
    pub dir: String,
    pub port: u16,
    pub dir_set: bool,
    pub env: BTreeMap<String, String>,
    pub env_file: String,
    pub download: BTreeMap<String, String>,
    pub setup: Vec<String>,
    pub on_ready: Vec<String>,
    pub stop: Vec<String>,
    pub ready: Option<Probe>,
    pub ready_timeout: Duration,
    pub restart: Restart,
    pub sleep: Sleep,
    pub console: String,
    /// The block's `url` template ([`crate::url`]); empty: none.
    pub url: String,
    pub after: Vec<Ref>,
    pub refs: Vec<Ref>,
}

/// A `task` block as written.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaskDecl {
    pub name: String,
    pub run: String,
    pub dir: String,
    pub env: BTreeMap<String, String>,
    pub env_file: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub manual: bool,
    pub after: Vec<Ref>,
    pub refs: Vec<Ref>,
}

/// A declared `output`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Output {
    pub name: String,
    pub value: String,
    pub description: String,
    /// The blocks its value reads (`container.db.url`: `db`).
    pub reads: Vec<String>,
    /// Declared `sensitive = true`, or reads a sensitive variable: shown only when asked for by name.
    pub sensitive: bool,
}

/// The stack's defaults for every command.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommandDefaults {
    pub ready_timeout: Duration,
    pub restart_policy: String,
    pub restart_backoff: Duration,
    pub restart_max_retries: i64,
    pub env: BTreeMap<String, String>,
}

/// The `defaults` block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Defaults {
    /// `dir`: the stack's base folder for the `dir` and `env_file` of apps, services and tasks. Absolute; empty when
    /// the block sets none (the base is then the folder of the file that declares each block).
    pub dir: String,
    /// Zero: only blocks with a sleep of their own sleep.
    pub idle_timeout: Duration,
    /// Every instance has its name, `<name>.<stack>.doze`: unless doze.hcl says `names = false`, and where the machine
    /// leads names to doze.
    pub names: bool,
    /// Why there are no names here though doze.hcl does not turn them off: each block is then at 127.0.0.1 and a port.
    pub unnamed: Option<Unnamed>,
    pub log_runs: i64,
    pub log_bytes: i64,
    pub commands: CommandDefaults,
}

/// Why a stack that would have names has none on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unnamed {
    /// `DOZE_ZONE=off`.
    SwitchedOff,
    /// The machine was not set up for them, or for another doze home.
    NotSetUp,
}

impl Defaults {
    /// Whether doze.hcl gives the stack names, wherever it runs: what a file may say does not depend on the machine.
    pub fn wants_names(&self) -> bool {
        self.names || self.unnamed.is_some()
    }

    /// Names as `wanted`, where `unnamed` says why there are none here.
    pub(crate) fn set_names(&mut self, wanted: bool, unnamed: impl FnOnce() -> Option<Unnamed>) {
        self.unnamed = if wanted { unnamed() } else { None };
        self.names = wanted && self.unnamed.is_none();
    }
}

/// The `tls` block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tls {
    pub enabled: bool,
    pub cert: String,
    pub key: String,
    pub required: bool,
}

/// A loaded, validated doze.hcl.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Config {
    /// What loads but is likely a mistake (`doze lint` prints these).
    pub warnings: Vec<String>,
    /// Those of them that say a container will start without what the file means it to have: `doze up` says them too,
    /// before anything starts.
    pub start_warnings: Vec<String>,
    pub listen: String,
    /// The doze home: `home`, `$DOZE_HOME`, or `~/.doze`.
    pub home: String,
    /// This project's state: `<home>/projects/<slug>` unless `data_dir` says.
    pub data_dir: String,
    /// The `stack` argument as written ("" when unset).
    pub stack_name: String,
    pub defaults: Defaults,
    pub tls: Tls,
    pub instances: Vec<Instance>,
    pub services: Vec<ServiceDecl>,
    pub tasks: Vec<TaskDecl>,
    pub containers: Vec<ContainerDecl>,
    pub outputs: BTreeMap<String, Output>,
    pub output_order: Vec<String>,
    /// The file (or folder) the config was loaded from.
    pub path: String,
    /// The folder the config is in, absolute.
    pub dir: String,
    pub places: Places,
    /// Without names, the port each block was given instead of its own (`spread.rs`), by that one and whose it is:
    /// `80 site`.
    pub moved_ports: BTreeMap<String, u16>,
    /// What it was read from.
    pub inputs: crate::inputs::Inputs,
}

/// Where a config says what it says: for a mistake found once it is read, which its message alone would not place.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Places {
    /// The header of each block that declares an instance, by the instance's name.
    pub blocks: BTreeMap<String, crate::error::At>,
    /// The `stack` argument, when there is one.
    pub stack: Option<crate::error::At>,
}

impl Config {
    /// Where the block that declares `name` is.
    pub fn place(&self, name: &str) -> Option<crate::error::At> {
        self.places.blocks.get(name).cloned()
    }

    /// Where the project keeps what doze applied and which tasks ran: `.doze/state.json` in the config's folder
    /// ([`Config::dir`]), the same file whether the config was named as a file, as its folder (`-c <folder>`) or
    /// found from inside it. The daemon writes it and `doze task` reads it.
    pub fn state_file(&self) -> std::path::PathBuf {
        doze_engine::applied::state_file_in(std::path::Path::new(&self.dir))
    }

    pub fn instance(&self, name: &str) -> Option<&Instance> {
        self.instances.iter().find(|i| i.name == name)
    }

    pub fn service(&self, name: &str) -> Option<&ServiceDecl> {
        self.services.iter().find(|s| s.name == name)
    }

    pub fn task(&self, name: &str) -> Option<&TaskDecl> {
        self.tasks.iter().find(|t| t.name == name)
    }

    pub fn declared_container(&self, name: &str) -> Option<&ContainerDecl> {
        self.containers.iter().find(|c| c.name == name)
    }
}
