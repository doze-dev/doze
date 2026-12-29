//! A loaded config as the engine runs it: every enabled module, app, service, task and container as a
//! `doze_engine::Service`, its needs from its dependencies (an `after` on a task included), its
//! sleep, and doze's own variables.
//!
//! A service's `download` is fetched by what the wiring gives (the daemon's `__fetch` child, pinned in doze.lock);
//! the engine asks it before each start.

use crate::model::{Command, Condition, Config, Defaults, Instance, Kind, Probe, Sleep, Spec};
use doze_engine::graph::Holds;
use doze_engine::stack::{Need, Planner, Service, Sleep as EngineSleep, Stack, When};
use doze_engine::tasks::Node;
use doze_engine::{Policy, Probe as EngineProbe, ProcessSpec, Restart, Step};
use doze_order::{Distinct, Keyed};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// What the engine needs besides the config.
pub struct Wiring<'a> {
    /// The planner of a module instance (the module pool).
    pub planner: &'a dyn Fn(&Instance) -> Arc<dyn Planner>,
    /// What asks for a block that stands for something another daemon runs; `None`: there is nothing to ask, and
    /// nothing waits for it.
    pub outside: &'a dyn Fn(&Instance) -> Option<Arc<dyn doze_engine::outside::Outside>>,
    /// doze's own variables for everything it runs (see [`ca_env`]).
    pub extra_env: BTreeMap<String, String>,
    /// What fetches a service's `download`; without it a block with one cannot start, and says why.
    pub fetch: Option<Arc<dyn doze_engine::Fetch>>,
}

impl std::fmt::Debug for Wiring<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wiring")
            .field("extra_env", &self.extra_env)
            .finish()
    }
}

/// The variables that point the usual clients at the doze certificate authority (Go's `caEnv`):
/// Node adds the root to its store; OpenSSL and Python replace theirs, so they get the bundle that
/// still holds the public roots. With no bundle (no system roots to put in it) those two are left
/// unset, never pointed at the doze root alone: the clients keep their own stores.
pub fn ca_env(root: &Path, bundle: Option<&Path>) -> BTreeMap<String, String> {
    let root = root.to_string_lossy().into_owned();
    let mut out = BTreeMap::from([
        ("DOZE_CA_FILE".to_owned(), root.clone()),
        ("NODE_EXTRA_CA_CERTS".to_owned(), root),
    ]);
    if let Some(bundle) = bundle {
        let bundle = bundle.to_string_lossy().into_owned();
        out.insert("SSL_CERT_FILE".to_owned(), bundle.clone());
        out.insert("REQUESTS_CA_BUNDLE".to_owned(), bundle);
    }
    out
}

/// The engine's stack for `cfg`.
pub fn to_stack(cfg: &Config, w: &Wiring<'_>) -> Stack {
    // What another daemon runs is asked for before each start of what needs it, and there is nothing here to run.
    let (used, kept): (Vec<&Instance>, Vec<&Instance>) = cfg
        .instances
        .iter()
        .filter(|i| i.enabled)
        .partition(|i| i.shared().is_some());
    let mut services: Vec<Service> = used
        .iter()
        .filter_map(|i| Some(Service::outside(&i.name, (w.outside)(i)?)))
        .collect();
    let mut names: BTreeSet<&str> = kept.iter().map(|i| i.name.as_str()).distinct();
    names.extend(
        services
            .iter()
            .filter_map(|s| cfg.instance(&s.name))
            .map(|i| i.name.as_str()),
    );
    services.extend(kept.iter().map(|i| service(i, w, &names)));
    let config_name = Path::new(&cfg.path).file_name().map_or_else(
        || "doze.hcl".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    Stack {
        name: cfg.stack(),
        config_name,
        home: PathBuf::from(&cfg.home),
        data_dir: PathBuf::from(&cfg.data_dir),
        idle_timeout: (cfg.defaults.idle_timeout > Duration::ZERO)
            .then_some(cfg.defaults.idle_timeout),
        services,
        nodes: nodes(cfg),
        extra_env: w.extra_env.clone(),
        state_file: cfg.state_file(),
        log_limits: log_limits(&cfg.defaults),
    }
}

/// Every instance doze.hcl declares, the disabled ones too, for the question which tasks ran against whose data: the one
/// answer for the engine's stack and for a plan made while no daemon runs.
pub fn nodes(cfg: &Config) -> BTreeMap<String, Node> {
    let all = cfg.instances.iter();
    all.map(|i| (i.name.clone(), node(i))).keyed()
}

/// One of [`nodes`].
pub fn node(i: &Instance) -> Node {
    Node {
        needs: i.deps.iter().map(|d| d.name.clone()).collect(),
        told: i.refs.iter().map(|r| r.name.clone()).collect(),
        task: i.kind() == Kind::Task,
        manual: matches!(&i.spec, Spec::Command(c) if c.manual),
    }
}

/// What the log store keeps: `defaults { log_runs, log_size }`; a value left out is 0, which is the store's own
/// default (5 runs, 10 MiB).
pub fn log_limits(d: &Defaults) -> doze_logstore::Options {
    doze_logstore::Options {
        max_runs: usize::try_from(d.log_runs).unwrap_or(0),
        max_bytes: u64::try_from(d.log_bytes).unwrap_or(0),
    }
}

/// One instance as the engine runs it (an instance added at run time); `names` are the instances its needs may name.
pub fn service(i: &Instance, w: &Wiring<'_>, names: &BTreeSet<&str>) -> Service {
    let (mut s, sleep) = match &i.spec {
        Spec::Command(c) if i.kind() == Kind::Task => (Service::task(&i.name, task(c)), c.sleep),
        Spec::Command(c) => {
            let mut spec = process(c, i.port);
            spec.udp_only = i.protocol == crate::model::Transport::Udp;
            spec.download = download(c, w.fetch.as_ref());
            let mut s = Service::process(&i.name, spec);
            if !c.watch.is_empty() {
                let globs: Vec<&str> = c.watch.iter().map(String::as_str).collect();
                s = s.watch(&c.dir, &globs);
            }
            (s, c.sleep)
        }
        _ => (Service::planned(&i.name, (w.planner)(i)), i.sleep),
    };
    if !i.shown.is_empty() {
        let shown = i.shown.clone();
        s.shown = doze_engine::stack::Shown::by(move |text| shown.owned(text));
    }
    s.sleep = engine_sleep(sleep);
    s.needs = needs(i);
    s.needs.retain(|n| names.contains(n.name.as_str()));
    s
}

fn needs(i: &Instance) -> Vec<Need> {
    let need = |d: &crate::model::Dependency| Need {
        name: d.name.clone(),
        when: match d.condition {
            Condition::Healthy => When::Healthy,
            Condition::Started => When::Started,
            Condition::Lazy => When::Lazy,
        },
    };
    i.deps.iter().map(need).collect()
}

/// What each instance of `cfg` holds while it runs, for who stops what a daemon left with no daemon there; one that was
/// switched off since may run still.
#[must_use]
pub fn holds(cfg: &Config) -> Holds {
    let all: Vec<(&str, Vec<Need>)> = (cfg.instances.iter())
        .map(|i| (i.name.as_str(), needs(i)))
        .collect();
    Holds::of(all.iter().map(|(name, needs)| (*name, needs.as_slice())))
}

fn engine_sleep(s: Sleep) -> EngineSleep {
    match (s.set, s.never) {
        (false, _) => EngineSleep::Default,
        (true, true) => EngineSleep::Never,
        (true, false) => EngineSleep::After(s.after),
    }
}

/// The key of the map form of `download` for this machine (Go's `platformKey`).
pub fn platform_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "mac",
        ("macos", _) => "mac_intel",
        (_, "aarch64") => "linux_arm",
        _ => "linux",
    }
}

/// A command's `download` for this machine, fetched by `fetch` (Go's `Download`).
fn download(
    c: &Command,
    fetch: Option<&Arc<dyn doze_engine::Fetch>>,
) -> Option<doze_engine::Download> {
    if c.download.is_empty() {
        return None;
    }
    let url = c
        .download
        .get("")
        .or_else(|| c.download.get(platform_key()))
        .cloned();
    let refuse = |why: String| -> Arc<dyn doze_engine::Fetch> { Arc::new(Refuse(why)) };
    let (url, fetch) = match (url, fetch) {
        (Some(u), Some(f)) => (u, f.clone()),
        (Some(u), None) => (u, refuse("nothing here fetches a download".into())),
        (None, _) => {
            let have: Vec<&str> = c.download.keys().map(String::as_str).collect();
            let why = format!(
                "download has no URL for this machine ({}); it has {}",
                platform_key(),
                have.join(", ")
            );
            (String::new(), refuse(why))
        }
    };
    Some(doze_engine::Download {
        url,
        dir_set: c.dir_set,
        fetch,
    })
}

/// A download that cannot be had, and why: said when the block starts, as Go said it.
struct Refuse(String);

impl doze_engine::Fetch for Refuse {
    fn fetch<'a>(
        &'a self,
        _url: &'a str,
    ) -> doze_engine::stack::BoxFuture<'a, Result<PathBuf, String>> {
        let why = self.0.clone();
        Box::pin(async move { Err(why) })
    }
}

/// A command line runs under `sh -c`, as Go runs it.
fn shell(line: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), line.into()]
}

fn steps(lines: &[String]) -> Vec<Step> {
    lines
        .iter()
        .map(|l| Step {
            line: l.clone(),
            argv: shell(l),
        })
        .collect()
}

fn probe(p: &Probe) -> EngineProbe {
    match p.kind.as_str() {
        "http" => EngineProbe::Http(p.arg.clone()),
        "log" => EngineProbe::Log(p.arg.clone()),
        "exec" => EngineProbe::Exec(shell(&p.arg)),
        _ => EngineProbe::Tcp,
    }
}

fn process(c: &Command, port: u16) -> ProcessSpec {
    let policy = match c.restart.policy.as_str() {
        "no" => Policy::No,
        "always" => Policy::Always,
        _ => Policy::OnFailure,
    };
    ProcessSpec {
        run: shell(&c.run),
        dir: PathBuf::from(&c.dir),
        env: c.env.clone(),
        env_file: (!c.env_file.is_empty()).then(|| PathBuf::from(&c.env_file)),
        port: (port > 0).then_some(port),
        direct: c.direct,
        ready: c.ready.as_ref().map(probe),
        ready_timeout: c.ready_timeout,
        stop_timeout: c
            .stop_timeout
            .unwrap_or(doze_engine::process::DEFAULT_STOP_TIMEOUT),
        restart: Restart {
            policy,
            backoff: c.restart.backoff,
            max_retries: u32::try_from(c.restart.max_retries).unwrap_or(u32::MAX),
        },
        setup: steps(&c.setup),
        on_ready: steps(&c.on_ready),
        stop: steps(&c.stop),
        service: c.service,
        download: None,
        udp_only: false,
    }
}

/// A task (Go's `runspec.TaskSpec`): its run line under `sh -c`, as Go runs it; its `env_file` read at each run.
fn task(c: &Command) -> doze_engine::tasks::TaskSpec {
    doze_engine::tasks::TaskSpec {
        run: shell(&c.run),
        dir: PathBuf::from(&c.dir),
        env: c.env.clone(),
        env_file: (!c.env_file.is_empty()).then(|| PathBuf::from(&c.env_file)),
        inputs: c.inputs.clone(),
        outputs: c.outputs.clone(),
        manual: c.manual,
        timeout: None,
    }
}
