//! The built-in process engine (`app` and `service` blocks; Go's `engine/process`): a command run directly on the host,
//! supervised, restarted per its policy, ready when its check passes.
//!
//! A run line comes here as argument words and is started as they stand; doze-config gives each line of doze.hcl to
//! `sh -c`.
//! A command doze fronts (`port` without `direct`) listens on a private port chosen at every start and told as `$PORT`
//! and `$HOST`; doze holds the declared port. `$DATA` is a folder of its own that survives restarts.

use crate::restart::Restart;
use crate::stack::{Endpoint, PlanCtx, Planned, Sleep};
use doze_module_proto::msg::run::{Plan, Process, Ready, StopHow};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where a fronted command listens, and what it is told as `$HOST`.
pub const PRIVATE_HOST: &str = "127.0.0.1";
/// How long a command may take to be ready unless its block says (Go's `runspec.DefaultReadyTimeout`).
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a command gets to stop once it is asked, unless its block says (`stop_timeout`): as long as Docker gives one.
pub const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// A `ready = …` check of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// `tcp()`: its port accepts a connection.
    Tcp,
    /// `http("/path")`: a GET of the path on its port answers 2xx.
    Http(String),
    /// `log("text")`: a line of its output contains the text.
    Log(String),
    /// `exec(…)`: a command exits 0.
    Exec(Vec<String>),
}

/// One `setup`, `on_ready` or `stop` command: as written (what the setup marker hashes, as Go did) and as words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub line: String,
    pub argv: Vec<String>,
}

impl Step {
    /// A step from its words; the line is the words joined by spaces.
    pub fn argv<I: IntoIterator<Item = S>, S: Into<String>>(argv: I) -> Step {
        let argv: Vec<String> = argv.into_iter().map(Into::into).collect();
        Step {
            line: argv.join(" "),
            argv,
        }
    }
}

/// A process block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    /// Program and arguments.
    pub run: Vec<String>,
    /// Where it runs.
    pub dir: PathBuf,
    /// Its `env`, over its `env_file`, over doze's own environment.
    pub env: BTreeMap<String, String>,
    pub env_file: Option<PathBuf>,
    /// The declared port.
    pub port: Option<u16>,
    /// It binds the declared port itself; doze does not front it.
    pub direct: bool,
    pub ready: Option<Probe>,
    pub ready_timeout: Duration,
    /// How long it gets to stop once it is asked, before it is killed ([`crate::exec::MAX_STOP_GRACE`] at most).
    pub stop_timeout: Duration,
    pub restart: Restart,
    pub setup: Vec<Step>,
    pub on_ready: Vec<Step>,
    pub stop: Vec<Step>,
    /// Declared as a `service` block rather than an `app` (Go's `Config.Service`): only the words of errors.
    pub service: bool,
    /// Fetched before each start (a `service`'s `download`).
    pub download: Option<Download>,
    /// Its port carries UDP only (`protocol = "udp"`): with no `ready` of its own it is ready once it runs, as
    /// nothing accepts a TCP connection to check.
    pub udp_only: bool,
}

/// What fetches a command's `download`: the host's (the engine opens no connection of its own).
pub trait Fetch: Send + Sync {
    /// Makes what `url` serves present and checked; the folder it runs in.
    fn fetch<'a>(&'a self, url: &'a str) -> crate::stack::BoxFuture<'a, Result<PathBuf, String>>;
}

/// A command something fetches before each start (Go's `runspec.Downloader`): present once, checked every time; it runs
/// in what was fetched unless its block set `dir`.
#[derive(Clone)]
pub struct Download {
    pub url: String,
    /// The block set `dir` itself: it runs there, not in the download.
    pub dir_set: bool,
    pub fetch: std::sync::Arc<dyn Fetch>,
}

impl std::fmt::Debug for Download {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Download")
            .field("url", &self.url)
            .field("dir_set", &self.dir_set)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Download {
    fn eq(&self, other: &Download) -> bool {
        self.url == other.url && self.dir_set == other.dir_set
    }
}

impl Eq for Download {}

impl ProcessSpec {
    /// A command run in `dir`.
    pub fn new<I: IntoIterator<Item = S>, S: Into<String>>(
        run: I,
        dir: impl Into<PathBuf>,
    ) -> ProcessSpec {
        ProcessSpec {
            run: run.into_iter().map(Into::into).collect(),
            dir: dir.into(),
            env: BTreeMap::new(),
            env_file: None,
            port: None,
            direct: false,
            ready: None,
            ready_timeout: DEFAULT_READY_TIMEOUT,
            stop_timeout: DEFAULT_STOP_TIMEOUT,
            restart: Restart::default(),
            setup: Vec::new(),
            on_ready: Vec::new(),
            stop: Vec::new(),
            service: false,
            download: None,
            udp_only: false,
        }
    }

    /// Sets one variable.
    pub fn env(mut self, key: &str, value: &str) -> ProcessSpec {
        self.env.insert(key.into(), value.into());
        self
    }

    /// Declares its port.
    pub fn port(mut self, port: u16) -> ProcessSpec {
        self.port = Some(port);
        self
    }

    /// Sets its readiness check.
    pub fn ready(mut self, probe: Probe) -> ProcessSpec {
        self.ready = Some(probe);
        self
    }

    /// Sets its restart policy.
    pub fn restart(mut self, restart: Restart) -> ProcessSpec {
        self.restart = restart;
        self
    }

    /// Whether doze fronts it (Go's `Proxied`): a declared port, not `direct`.
    pub fn proxied(&self) -> bool {
        self.port.is_some() && !self.direct
    }

    /// The port it listens on for this start: the private one when fronted, else the declared one.
    pub fn listen_port(&self, private: Option<u16>) -> Option<u16> {
        if self.proxied() { private } else { self.port }
    }

    /// The variables it is given on top of doze's environment (Go's `envFor`).
    pub fn env_for(&self, ctx: &PlanCtx, private: Option<u16>) -> BTreeMap<String, String> {
        self.env_with(ctx, private, self.env_file_vars().unwrap_or_default())
    }

    /// [`Self::env_for`], with what [`Self::env_file_vars`] read.
    pub(crate) fn env_with(
        &self,
        ctx: &PlanCtx,
        private: Option<u16>,
        from_file: BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        let mut env = from_file;
        env.extend(self.env.clone());
        env.insert("DATA".into(), ctx.data_dir.to_string_lossy().into_owned());
        if let (true, Some(p)) = (self.proxied(), private) {
            env.insert("PORT".into(), p.to_string());
            env.insert("HOST".into(), PRIVATE_HOST.into());
        }
        env
    }

    /// What its program gets of its `env_file` as the file is now: not a variable that the block's `env` or doze sets
    /// over it. Nothing without an `env_file`; an error when the file cannot be read.
    pub(crate) fn env_file_vars(&self) -> std::io::Result<BTreeMap<String, String>> {
        let Some(file) = &self.env_file else {
            return Ok(BTreeMap::new());
        };
        Ok(self.gets_of(doze_os::dotenv::read(file)?))
    }

    /// What its program gets of the `vars` of its `env_file`.
    pub(crate) fn gets_of(&self, mut vars: BTreeMap<String, String>) -> BTreeMap<String, String> {
        let dozes =
            |name: &str| name == "DATA" || self.proxied() && ["PORT", "HOST"].contains(&name);
        vars.retain(|name, _| !self.env.contains_key(name) && !dozes(name));
        vars
    }

    fn ready_check(&self, port: Option<u16>) -> Option<Ready> {
        let probe = match (&self.ready, port) {
            (Some(p), _) => p.clone(),
            (None, Some(_)) if !self.udp_only => Probe::Tcp,
            (None, _) => return None,
        };
        let at = format!("{PRIVATE_HOST}:{}", port.unwrap_or(0));
        Some(match probe {
            Probe::Tcp => Ready::Tcp(at),
            Probe::Http(path) => Ready::Http(format!("http://{at}{path}")),
            Probe::Log(text) => Ready::LogLine(regex::escape(&text)),
            Probe::Exec(argv) => Ready::Exec(argv),
        })
    }

    /// What Go's `BindPort` refused as the block was read, with `sleep` the block's own: an app that sleeps must be
    /// fronted (only a connection through doze's listener wakes it), and a fronted app may not choose its own `PORT`
    /// or `HOST` (it would listen where doze is not forwarding, usually on the port doze holds).
    pub fn check_block(&self, sleep: Sleep) -> Result<(), String> {
        let what = if self.service { "service" } else { "app" };
        if let (Sleep::After(d), false) = (sleep, self.proxied()) {
            return Err(format!(
                "sleep = \"{}\" needs doze to hold the {what}'s port, so that a connection can wake it: declare a `port`, and do not set `direct`",
                crate::spoken::duration(d)
            ));
        }
        if let (None, Some(Probe::Tcp | Probe::Http(_))) = (self.port, &self.ready) {
            let kind = if matches!(self.ready, Some(Probe::Tcp)) {
                "tcp"
            } else {
                "http"
            };
            return Err(format!("ready = {kind}(…) needs a `port` to probe"));
        }
        if let (true, Some(port)) = (self.proxied(), self.port) {
            for name in ["PORT", "HOST"] {
                if self.env.contains_key(name) {
                    return Err(format!(
                        "env sets {name}, but doze chooses it for an app with a `port`: remove it from env (the app is started with ${name}), or set `direct = true` to have the app bind {port} itself"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Checks what Go checked before a start: its folder exists, its `env_file` exists.
    pub fn check(&self, name: &str) -> Result<(), String> {
        if !self.dir.is_dir() {
            return Err(format!(
                "app \"{name}\": dir \"{}\" does not exist",
                self.dir.display()
            ));
        }
        if let Some(f) = &self.env_file
            && !f.exists()
        {
            return Err(format!(
                "{name}: env_file {} does not exist; create it (often by copying .env.example), or remove env_file from the block",
                f.display()
            ));
        }
        if self.run.is_empty() {
            return Err(format!("{name}: run is empty"));
        }
        Ok(())
    }

    /// The plan for one start, `private` being the port picked for it when fronted.
    pub fn planned(&self, ctx: &PlanCtx, private: Option<u16>) -> Result<Planned, String> {
        self.planned_with(ctx, private, self.env_file_vars().unwrap_or_default())
    }

    /// [`Self::planned`], with what [`Self::env_file_vars`] read.
    pub(crate) fn planned_with(
        &self,
        ctx: &PlanCtx,
        private: Option<u16>,
        from_file: BTreeMap<String, String>,
    ) -> Result<Planned, String> {
        self.check(&ctx.name)?;
        let (program, args) = self.run.split_first().ok_or("an empty run line")?;
        let port = self.listen_port(private);
        let process = Process {
            name: ctx.name.clone(),
            program: program.clone(),
            args: args.to_vec(),
            env: self.env_with(ctx, private, from_file),
            dir: Some(self.dir.to_string_lossy().into_owned()),
            after: Vec::new(),
            ready: self.ready_check(port),
            hooks: Vec::new(),
            // A command is asked with SIGTERM, not the SIGINT a database is written against (Go's `TermFirst`).
            stop: Some(StopHow::Terminate),
            stop_grace_ms: u32::try_from(self.stop_timeout.as_millis()).ok(),
            notify: false,
        };
        let backend = port
            .map(|p| format!("{PRIVATE_HOST}:{p}"))
            .unwrap_or_default();
        Ok(Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint { backend },
            restart: Some(self.restart),
            supervised: true,
            ready_within: self.ready_timeout,
        })
    }
}

/// doze's own variables that name a file (the authority's root and bundle): given only while the file is there.
pub const FILE_VARS: [&str; 4] = [
    "DOZE_CA_FILE",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
];

/// Adds doze's own variables (`extra`) to `env`, what a process is given on top of doze's environment (Go's
/// `envWithExtra`). A variable the block chose on purpose wins (an app pointing `REQUESTS_CA_BUNDLE` at a corporate
/// bundle keeps it); one that merely repeats what doze itself inherited is replaced, as an inherited one is.
///
/// A variable in [`FILE_VARS`] whose file is gone when the process starts is not given at all (`doze trust --remove` or
/// `dns-setup --uninstall` took the authority away after the daemon started): a client pointed at a missing store
/// fails every https call, where without the variable it keeps its own.
pub fn with_extra(env: &mut BTreeMap<String, String>, extra: &BTreeMap<String, String>) {
    for (k, v) in extra {
        if FILE_VARS.contains(&k.as_str()) && !Path::new(v).is_file() {
            continue;
        }
        let chosen = env
            .get(k)
            .is_some_and(|own| std::env::var(k).ok().as_deref() != Some(own.as_str()));
        if !chosen {
            env.insert(k.clone(), v.clone());
        }
    }
}

/// How the reaper treats an instance (Go: the kind's default, then the spec's `IdleAfter`, then the block's `sleep`):
/// `(always_on, own idle time)`.
pub fn idle_policy(supervised: bool, proxied: bool, sleep: Sleep) -> (bool, Option<Duration>) {
    match sleep {
        Sleep::Never => (true, None),
        Sleep::After(d) => (false, Some(d)),
        // A supervised command stays on, unless doze fronts it: then it sleeps after the stack's time.
        Sleep::Default => (supervised && !proxied, None),
    }
}

/// [`idle_policy`] of `svc` before it ever ran: what waits for a person to wake it is said of a stack that just started.
pub(crate) fn declared_policy(svc: &crate::Service) -> (bool, Option<Duration>) {
    use crate::stack::Kind;
    match &svc.kind {
        Kind::Process(spec) => idle_policy(true, spec.proxied(), svc.sleep),
        Kind::Planned(planner) => idle_policy(planner.supervised(), false, svc.sleep),
        Kind::Task(_) | Kind::Outside(_) => (false, None),
    }
}

/// Why an instance is never put to sleep for being idle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stays {
    /// Its block says `sleep = "never"`. A connection wakes it all the same when it was put to sleep: one that none can wake is
    /// one of the others, whatever its block says.
    Told,
    /// It has no port, so no connection could wake it.
    NoPort,
    /// It has one and holds it itself: `direct = true`, or a module doze does not sit in front of.
    OwnPort,
}

impl Stays {
    /// Its word on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Stays::Told => "told",
            Stays::NoPort => "no_port",
            Stays::OwnPort => "own_port",
        }
    }
}

/// Why `i`, run as `svc` says, stays up; `None` when it sleeps ([`idle_policy`] decided which).
pub fn stays(i: &crate::Instance, svc: &crate::Service) -> Option<Stays> {
    if !i.always_on {
        return None;
    }
    let port = match &svc.kind {
        crate::stack::Kind::Process(spec) => spec.port.is_some(),
        _ => !i.backend.is_empty(),
    };
    Some(match (wakes_by_connection(svc), port) {
        (true, _) => Stays::Told,
        (_, true) => Stays::OwnPort,
        (_, false) => Stays::NoPort,
    })
}

/// Whether doze sits in front of `svc`, so that a connection to its address starts it.
pub fn wakes_by_connection(svc: &crate::Service) -> bool {
    match &svc.kind {
        crate::stack::Kind::Process(spec) => spec.proxied(),
        crate::stack::Kind::Planned(planner) => !planner.supervised(),
        _ => false,
    }
}

/// What an `env_file` sets, read as every `.env` is ([`doze_os::dotenv`]). A missing file gives nothing.
pub fn parse_env_file(path: &Path) -> BTreeMap<String, String> {
    doze_os::dotenv::read(path).unwrap_or_default()
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
