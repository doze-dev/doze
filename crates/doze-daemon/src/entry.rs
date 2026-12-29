//! `doze __daemon --config <path>` (Go's `runDaemon`): the stack's doze.hcl loaded through doze-config, made the
//! engine's stack, and served over control protocol 2 on its socket until SIGTERM or SIGINT; then the engine stops
//! everything it started and the socket and pid file go.
//!
//! Module blocks go through the module catalog ([`crate::catalog`]): each type's build is found through F1 (a `__fetch`
//! child, pinned in `doze.lock`), its module started in the pool, and what it declares (manifest, attributes,
//! connection) is what the config and the views see. The instances doze sits in front of get a listener on their
//! declared address ([`crate::front`]): a connection wakes them.

use crate::catalog::{Catalog, Fetched, NoEngineBuilds};
use crate::ctl::{self, RunDir};
use crate::front::{Front, Fronted};
use crate::names::{BindError, Zone};
use crate::planners::Grant;
use crate::{Daemon, Labels, StackInfo};
use doze_config::Kind;
use doze_fetch::child::ChildDownloads;
use doze_order::Keyed;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

/// The argument that makes `__daemon` check doze.hcl through its modules once (the `lint` op's pass) and print the
/// answer as one JSON line, serving nothing: `doze lint` with no daemon running.
pub const LINT_ARG: &str = "--lint";

/// Runs the daemon for `args` (what follows `__daemon`) as `build`, the doze it says it runs; its exit code.
pub fn main(args: &[String], build: &doze_control::Build) -> ExitCode {
    let version = build.version.as_str();
    crate::asleep::told(args);
    crate::came_back::told(args);
    let config = args
        .iter()
        .position(|a| a == "--config")
        .and_then(|i| args.get(i + 1))
        .map_or_else(|| PathBuf::from("doze.hcl"), PathBuf::from);
    // Small on purpose: a stack daemon mostly waits, and the default (a worker per core, 512 blocking threads) left it at
    // ~40 threads; the control socket runs on the two workers too. Four blocking threads take the disk and process-table
    // work: mostly short, but the file lock waits up to 1 s for another doze, and a request's long jobs (lint,
    // `up`'s resolver wait) run for seconds, so those hold two at most (`Daemon::heavy`). Whatever waits for the
    // containers engine, a reset's wipe too, has a thread of its own (`doze_os::task::apart`): one that hangs would take all four, and then
    // the daemon serves nobody. Past four, jobs queue.
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            crate::say::say(format_args!("runtime: {e}"));
            return ExitCode::FAILURE;
        }
    };
    if args.iter().any(|a| a == LINT_ARG) {
        return crate::lint::main(&rt, &config, version);
    }
    if load::is_host(&config) {
        doze_names::use_the_machines();
    }
    doze_engine::warnings::install();
    running::raise_open_files();
    let ran = rt.block_on(run(&config, build));
    // Dropping the runtime would wait for every blocking task to end; one stuck in the kernel (a read nothing will
    // answer) would keep a stopped daemon alive for ever. The engine has shut down by now: give stragglers a moment.
    rt.shutdown_timeout(std::time::Duration::from_secs(5));
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            crate::say::say(format_args!("{e}"));
            ExitCode::FAILURE
        }
    }
}

/// A stack made ready to serve: its config, its engine (module instances planned through the catalog), what the
/// views say of each instance, and its names: each instance doze fronts is placed and bound before the engine is
/// built, because what its module is told (its grant) is where it was put.
#[derive(Debug)]
pub struct Assembled {
    pub cfg: doze_config::Config,
    pub engine: doze_engine::Engine,
    pub labels: BTreeMap<String, Labels>,
    /// Module instances whose module says doze does not sit in front of them.
    pub supervised: BTreeSet<String>,
    /// Each module instance, for its data, console and client.
    pub modules: Modules,
    /// The instances doze sits in front of.
    pub fronted: Vec<Fronted>,
    /// The stack in the zone (names off: claims nothing).
    pub zone: Arc<Zone>,
    /// Client TLS for modules that take their own connections (the `tls` block).
    pub tls: Option<crate::tls::WireTls>,
    /// The stack's containers, made ready at `up` ([`crate::container::prepare_all`]).
    pub containers: crate::container::Containers,
    /// The shared containers this stack uses, and the daemon that runs them.
    pub(crate) uses: (crate::share::Hidden, crate::share::Uses),
    bound: BTreeMap<String, doze_bind::Bound>,
}

/// Module instances by name.
pub type Modules = BTreeMap<String, Arc<doze_engine::modules::ModuleInstance>>;

impl Assembled {
    /// The instances doze sits in front of.
    pub fn fronted(&self) -> Vec<Fronted> {
        self.fronted.clone()
    }

    /// Opens every listener bound at assembly (once; a second call opens nothing), and joins the zone's resolver and
    /// front door. Connections wait until [`Front::take`].
    pub fn open_front(&mut self) -> Front {
        let bound = std::mem::take(&mut self.bound);
        Front::open(&self.engine, self.zone.clone(), &self.fronted, bound)
    }
}

/// Loads the stack at `config` with `catalog` (on a blocking thread: the catalog asks its modules as the config is
/// read) and builds its engine. `env` is read before this process's environment (a test's `DOZE_HOME`).
pub async fn assemble(
    config: &Path,
    version: &str,
    catalog: Arc<Catalog>,
    env: BTreeMap<String, String>,
) -> Result<Assembled, String> {
    let (path, version) = (config.to_string_lossy().into_owned(), version.to_owned());
    let placed = doze_os::task::blocking(move || {
        let joins = crate::share::Joins::new(&env, this_doze()?, &version)?;
        let cfg = load::load_or(&path, &version, catalog.as_ref(), env, &joins)
            .map_err(|e| crate::not_loaded::said(&e))?;
        let supervised = supervised_of(&cfg, &catalog);
        let zone = Arc::new(Zone::for_config(&cfg)?);
        let tls = crate::tls::for_config(&cfg)?;
        let run_dir = Path::new(&cfg.data_dir).join("run");
        let fronted: Vec<Fronted> = cfg
            .instances
            .iter()
            .filter_map(|i| {
                fronted_one(i, catalog.as_ref(), supervised.contains(&i.name), &run_dir)
            })
            .collect();
        let (grants, bound, unreachable) = bind_all(&zone, &fronted, &run_dir, |name| {
            names_would_help(&cfg, name)
        })?;
        zone.record_domains(&app_domains(&cfg));
        let placed = as_bound(&grants, &bound);
        let stack = stack(&cfg, &catalog, &placed, &joins);
        let uses = (joins.hidden().clone(), joins.uses());
        let mut labels = labels(&cfg, catalog.as_ref(), &placed, &uses.1);
        for (name, b) in &bound {
            if let Some(l) = labels.get_mut(name) {
                bound_labels(l, b.instances.get(name), &zone, name);
            }
        }
        let unbound = (bound, unreachable);
        Ok::<_, String>((
            cfg, labels, stack, supervised, fronted, zone, tls, unbound, uses,
        ))
    })
    .await
    .map_err(|e| e.to_string())??;
    let (
        cfg,
        labels,
        (stack, modules, containers),
        supervised,
        fronted,
        zone,
        tls,
        (bound, unreachable),
        uses,
    ) = placed;
    let engine = doze_engine::Engine::new(stack).map_err(|e| e.to_string())?;
    for (name, why) in &unreachable {
        engine
            .set_unreachable(name, why)
            .map_err(|e| e.to_string())?;
    }
    Ok(Assembled {
        cfg,
        engine,
        labels,
        supervised,
        modules,
        fronted,
        zone,
        tls,
        containers,
        uses,
        bound,
    })
}

/// The module instances that restart what they run themselves.
fn supervised_of(cfg: &doze_config::Config, catalog: &Catalog) -> BTreeSet<String> {
    let modules = cfg.instances.iter().filter(|i| i.kind() == Kind::Module);
    let supervised = modules.filter(|i| {
        catalog
            .manifest_for(&i.ty, &i.version)
            .is_some_and(|m| m.supervised)
    });
    supervised.map(|i| i.name.clone()).collect()
}

/// What each fronted instance is granted, the listeners bound, and the instances none of whose listeners could be
/// opened, each with why (an address something else holds). A name another program holds stops the stack.
type Binds = (
    BTreeMap<String, Grant>,
    BTreeMap<String, doze_bind::Bound>,
    Vec<(String, String)>,
);

/// What to add to a port that is taken on 127.0.0.1, when `name` is there only because this machine has no names.
fn names_would_help(cfg: &doze_config::Config, name: &str) -> &'static str {
    let missing = cfg.defaults.unnamed == Some(doze_config::model::Unnamed::NotSetUp);
    match cfg.instance(name) {
        Some(i) if missing && !doze_config::ports::holds_own_port(i) => {
            ". With .doze names it has an address of its own, and no other program is in its way: doze dns-setup"
        }
        _ => "",
    }
}

/// Grants and binds every fronted instance of the plan (see [`Binds`]); `help` is what to add to a port that is taken.
fn bind_all(
    zone: &Zone,
    fronted: &[Fronted],
    run_dir: &Path,
    help: impl Fn(&str) -> &'static str,
) -> Result<Binds, String> {
    let plan = zone.plan(fronted)?;
    let mut grants = BTreeMap::new();
    let mut bound = BTreeMap::new();
    let mut unreachable = Vec::new();
    for f in fronted {
        grants.insert(f.name.clone(), zone.grant(&plan, f, run_dir));
        match zone.bind(&plan, f, run_dir) {
            Ok(b) => {
                bound.insert(f.name.clone(), b);
            }
            Err(BindError::Held(e)) => return Err(e),
            // Go refused to start the stack. The rest of it runs here; this instance is failed with the reason (which
            // names the address), and every wake of it fails with that, so `status` and `up` say so.
            Err(e) => {
                let more = match &e {
                    BindError::Busy(_) => help(&f.name),
                    _ => "",
                };
                let said = format!("{e}{more}");
                eprintln_daemon(&said);
                unreachable.push((f.name.clone(), said));
            }
        }
    }
    Ok((grants, bound, unreachable))
}

fn eprintln_daemon(line: &str) {
    crate::say::say(format_args!("{line}"));
}

/// What the status op says of the stack, and the doze this daemon says it runs in every hello.
fn info_of(cfg: &doze_config::Config, build: &doze_control::Build) -> StackInfo {
    StackInfo {
        listen: cfg.listen.clone(),
        dir: cfg.dir.clone(),
        loaded: Some(std::time::SystemTime::now()),
        build: build.clone(),
        outputs: outputs_of(cfg),
    }
}

/// The `output` blocks as `cfg` evaluated them, in declared order.
pub(crate) fn outputs_of(cfg: &doze_config::Config) -> Vec<doze_control::OutputView> {
    cfg.output_order
        .iter()
        .filter_map(|n| cfg.outputs.get(n))
        .map(|o| doze_control::OutputView {
            name: o.name.clone(),
            value: o.value.clone(),
            description: o.description.clone(),
            sensitive: o.sensitive,
            reads: o.reads.clone(),
            unreachable: String::new(),
        })
        .collect()
}

/// Every app's own domains (`dev.acme.com`), for the routes record.
fn app_domains(cfg: &doze_config::Config) -> Vec<String> {
    cfg.instances
        .iter()
        .filter(|i| i.enabled)
        .flat_map(|i| i.domains.iter().cloned())
        .collect()
}

/// The grants as the views say them: a routed listener whose port was taken was bound on another, and a link names that one.
fn as_bound(
    grants: &BTreeMap<String, Grant>,
    bound: &BTreeMap<String, doze_bind::Bound>,
) -> BTreeMap<String, Grant> {
    grants
        .iter()
        .map(|(name, g)| {
            let at = bound.get(name).and_then(|b| b.instances.get(name));
            (
                name.clone(),
                at.map_or_else(|| g.clone(), |b| at_ports(g, &bound_ports(b))),
            )
        })
        .keyed()
}

/// What binding says of an instance for the views: where it really listens, and a name of its another program holds.
fn bound_labels(l: &mut Labels, b: Option<&doze_bind::BoundInstance>, zone: &Zone, name: &str) {
    if let Some(main) = b.and_then(|b| b.listeners.get(doze_module_proto::network::MAIN)) {
        l.endpoint = main.public.to_string();
        l.bind = l.endpoint.clone();
    }
    if let Some(who) = zone.held(name) {
        l.name_held = who;
    }
}

/// How long a daemon asked to stop waits for a reset, an add or a remove that is under way. `doze down`
/// waits this much longer for the daemon (its `STOP_WAIT`).
const WORK_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

fn say_line(line: String) {
    crate::say::say(format_args!("{line}"));
}

/// Waits until the daemon is asked to stop, or ends by itself (who decided that says why). From then on it says that it stops.
async fn until_asked(
    stop: &mut doze_os::signal::Stop,
    daemon: &Daemon,
    run: &RunDir,
) -> crate::stopping::Stopping {
    let why = tokio::select! {
        asked = stop.next() => asked.map_or_else(|e| format!(" ({e})"), |()| " (asked to)".into()),
        () = daemon.left() => String::new(),
    };
    if let Some(kept) = &daemon.inner.kept {
        kept.close();
    }
    let mut say = || crate::say::say(format_args!("stopping{why}"));
    crate::stopping::Stopping::begin(daemon.engine(), run, &mut say)
}

async fn run(config: &Path, build: &doze_control::Build) -> Result<(), String> {
    // The stop handlers first: once the socket or the pid file exists, a stop must be a graceful one, not the
    // default SIGTERM that ends the process mid-way (embed.rs on macOS: stopped by the signal, not after it).
    let mut stop = doze_os::signal::install().map_err(|e| format!("catching stop signals: {e}"))?;
    // Before the catalog starts a single module: a second daemon for this stack says so and nothing else runs.
    let (run, _alone, told) = no_daemon_yet(config, &build.version)?;
    #[cfg(debug_assertions)]
    slow_start::slow_start_for_tests().await;
    let catalog = Arc::new(catalog(config)?);
    let mut assembled = assemble(config, &build.version, catalog.clone(), BTreeMap::new()).await?;
    crate::started_pins::add_new(&run, &crate::started_pins::lock_of(config));
    // Before the front opens and anything can start: what a daemon of this stack that was killed left running.
    running::stop_leftovers(&assembled.engine, &assembled.cfg).await;
    let resets = running::finish_resets(&assembled.engine, &assembled.containers.now()).await;
    let front = Arc::new(assembled.open_front());
    let Assembled {
        cfg,
        engine,
        mut labels,
        modules: instances,
        zone,
        tls,
        containers,
        uses: (hidden, uses),
        ..
    } = assembled;
    let settling = running::start_containers(&engine, &containers);
    for (name, l) in &mut labels {
        crate::ports_beside::opened(l, &front, name);
    }
    catalog.attach(&engine);
    // Loading took a while: one started meanwhile still wins.
    refuse_if_running(&run)?;
    let kept = crate::came_back::Kept::start(&run, &engine).await;
    // The idle reaper and the health prober (Go's `RunReaper`, `RunHealthProber`), and the module pool's own.
    let background = engine.background();
    let modules = doze_os::task::spawn(running::reap_modules(catalog.clone()));
    let live = crate::live::Live::new(
        catalog.clone(),
        config,
        &build.version,
        BTreeMap::new(),
        front.clone(),
    );
    let daemon = Daemon::new(engine.clone(), labels, info_of(&cfg, build))
        .with_modules(instances)
        .with_containers(containers.clone())
        .with_uses(uses)
        .with_live(live)
        .with_kept(kept)
        .sharing_if(&cfg, crate::entry::this_program());
    crate::resets_owed::hold(&daemon, resets);
    daemon.answer_front_of(&front, tls, cfg.stack(), PathBuf::from(&cfg.dir));
    let (meters, owned) = running::watch(&daemon);
    let shared = crate::share::begin(&daemon, hidden, told, &front).await;
    let (stack, socket) = (cfg.stack(), run.socket());
    let serving = serve(&daemon, &run)?;
    crate::say::say(format_args!("serving {stack} on {}", socket.display()));
    let stopping = until_asked(&mut stop, &daemon, &run).await;
    daemon.closes();
    serving.stop();
    crate::admin::let_work_end(&daemon, WORK_WAIT, stopping.told_now(), &mut say_line).await;
    // Before the front closes, which releases every name: parked, they keep resolving until the stack is back.
    zone.park();
    modules.abort();
    meters.abort();
    drop((background, shared));
    running::shut_down(&engine, stop, &stopping).await;
    running::settle_containers(settling, &containers, (&daemon, owned), &stopping).await;
    daemon.last_words().await;
    front.close();
    zone.close().await;
    drop(stopping);
    let _ = std::fs::remove_file(run.pid_file());
    Ok(())
}

/// This very program, which runs itself for what is done beside it.
pub(crate) fn this_doze() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("this program's path: {e}"))
}

/// The catalog for the stack at `config`: module builds through a `__fetch` child of this very program, and the lock
/// beside doze.hcl.
pub(crate) fn catalog(config: &Path) -> Result<Catalog, String> {
    let program = this_doze()?;
    let fetch = ChildDownloads {
        program,
        args: Vec::new(),
        env: Vec::new(),
    };
    let lock = crate::started_pins::lock_of(config);
    let home = doze_os::home::doze_home().map_err(|e| format!("the doze home: {e}"))?;
    let services = crate::downloads::ServiceDownloads {
        child: fetch.clone(),
        lock: lock.clone(),
        home: home.clone(),
    };
    Ok(Catalog::new(
        tokio::runtime::Handle::current(),
        Arc::new(Fetched(fetch)),
        Arc::new(NoEngineBuilds),
        lock,
        home,
    )
    .with_service_downloads(Arc::new(services)))
}

/// The lock a daemon holds for its whole life, held until dropped.
#[derive(Debug)]
pub struct DaemonLock(std::fs::File, #[allow(dead_code)] doze_os::fs::Opened);

/// In so many words: a program that another thread starts at this moment has a copy of the open file until it runs, and
/// closed only, the lock would look held for that long.
impl Drop for DaemonLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// The lock a daemon holds for its whole life. Whoever holds it is the one process that may start, or stop, what
/// the stack's records name. It is waited for no longer than two seconds: a command looking at who holds the lock has
/// it shared for an instant ([`crate::lock_holder`]), which a loaded machine can stretch, and that must not read as
/// another daemon. It blocks that long when a daemon does hold it, so it is asked for once, by a daemon as it starts and
/// by a `down` that found no daemon, and never in a loop.
///
/// # Errors
/// Another process holds it (a daemon running or starting), or it could not be opened.
pub(crate) fn daemon_lock(run: &RunDir) -> Result<DaemonLock, String> {
    const WAIT: std::time::Duration = std::time::Duration::from_secs(2);
    const BETWEEN: std::time::Duration = std::time::Duration::from_millis(5);
    let path = run.path().join("doze.daemon.lock");
    let open = || {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            // To read too, for a pipe by that name is waited for otherwise.
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| e.to_string())
    };
    let mut held = open()?;
    let until = std::time::Instant::now() + WAIT;
    loop {
        match held.try_lock() {
            // The folder was deleted while this waited: the lock is another file's now.
            Ok(()) if !doze_os::fs::still_at(&held, &path) => {
                doze_os::fs::private_dir(run.path()).map_err(|e| e.to_string())?;
                held = open()?;
            }
            Ok(()) => {
                // Whatever an earlier holder wrote of itself is no longer so.
                let _ = held.set_len(0);
                return Ok(DaemonLock(held, doze_os::fs::Opened::at(&path)));
            }
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                std::thread::sleep(BETWEEN);
            }
            Err(std::fs::TryLockError::WouldBlock) => break,
            Err(std::fs::TryLockError::Error(e)) => return Err(e.to_string()),
        }
    }
    Err(format!(
        "another doze daemon is starting for {}",
        run.path().display()
    ))
}

/// Writes what the lock's holder says of itself, in place of whatever the file held.
pub(crate) fn write_holder(held: &DaemonLock, said: &str) -> std::io::Result<()> {
    use std::io::{Seek as _, Write as _};
    let mut held = &held.0;
    held.set_len(0)?;
    held.rewind()?;
    writeln!(held, "{said}")?;
    held.flush()
}

/// This process as the lock's holder: its pid, and the mark that tells it from any later process given that pid; then the
/// folder of the project it serves, which nothing else in the state folder says when the project has no record there.
fn name_holder(held: &DaemonLock, config: &Path) -> std::io::Result<()> {
    let pid = std::process::id();
    let folder = crate::state_folder::project_of(config);
    let serves = crate::state_folder::serves_line(folder.as_deref());
    match doze_os::identity::mark(pid) {
        Some(mark) => write_holder(held, &format!("{pid} {mark}{serves}")),
        None => write_holder(held, &format!("{pid}{serves}")),
    }
}

/// The refusal to start a stack whose data is on its way from one folder to another.
fn half_way(plan: &doze_projects::half_way::Plan) -> String {
    let what = "doze was stopped while it moved data of this stack";
    let shown = doze_os::fs::shown;
    match plan.hopeless() {
        Some((gone, file)) => format!(
            "{what}: nothing was moved, and {}, which was to be, is not there any more. Delete {}, which only says what was planned, then run doze up",
            shown(&gone),
            shown(&file)
        ),
        None => format!(
            "{what}: {}. Run doze up {}, which goes on",
            plan.places(),
            plan.kind.flag()
        ),
    }
}

/// The stack's run folder, made, when no daemon serves it yet: the data folder comes from doze.hcl read without its
/// modules (the shape pass), so nothing starts before this answers.
pub(crate) fn no_daemon_yet(
    config: &Path,
    version: &str,
) -> Result<(RunDir, DaemonLock, crate::share::Told), String> {
    if let Ok(home) = doze_os::home::doze_home()
        && let Err(e) = doze_os::home::close(&home)
    {
        crate::say::say(format_args!(
            "{} stays open to other accounts: {e}",
            home.display()
        ));
    }
    let path = config.to_string_lossy();
    let shape = with_options(version, &doze_config::NoModules, BTreeMap::new(), |o| {
        load::read(&path, o, true).map(|cfg| doze_config::plain::noted(&path, o, cfg))
    })?;
    load::adopt_legacy(&shape)?;
    let run = RunDir::of(Path::new(&shape.data_dir));
    doze_os::fs::private_dir(run.path()).map_err(|e| e.to_string())?;
    refuse_if_running(&run)?;
    // Held for this daemon's life (the OS drops it with the process): two started at once cannot both get here.
    let held = daemon_lock(&run)?;
    // The holder says who it is, in the lock itself: whoever finds the lock held reads there which process is the
    // daemon, from its first moment (before any pid file), and needs no clock to tell it from another process.
    name_holder(&held, config).map_err(|e| format!("writing the daemon lock: {e}"))?;
    // Whoever starts it: not empty while its data is on its way from one folder to another.
    if let Some(plan) = doze_projects::half_way::Plan::of(Path::new(&shape.data_dir))? {
        return Err(half_way(&plan));
    }
    // Whoever starts it: data is not left behind in another place unless a person said yes to it.
    let moves = crate::places::moves(&run, &shape)?;
    if let Some(why) = crate::places::refusal(&moves) {
        return Err(format!("{why}. Run doze up, which asks"));
    }
    crate::places::accept(&run, &shape)
        .map_err(|e| format!("writing down where the stack's data is: {e}"))?;
    let told = crate::share::Told::of(&run, &shape)
        .map_err(|e| format!("writing down which shared containers the stack uses: {e}"))?;
    // This daemon's alone now: what it starts with is recorded for `doze sync` (a failure only loses that).
    if let Err(e) = ctl::write_record(&run, &shape) {
        crate::say::say(format_args!(
            "could not record what of doze.hcl it starts with: {e}"
        ));
    }
    // Before it listens at any: from then on they are not free.
    crate::moved_ports::record(&run, &shape)
        .map_err(|e| format!("writing down the ports it gives: {e}"))?;
    // And the module pins of doze.lock it starts with, so `doze up` sees a pin moved since.
    if let Err(e) = crate::started_pins::write(&run, &crate::started_pins::lock_of(config)) {
        crate::say::say(format_args!(
            "could not record the module pins it starts with: {e}"
        ));
    }
    Ok((run, held, told))
}

/// Its pid is on file before its socket answers: whoever reaches this daemon finds its pid too. The file stays when it cannot
/// serve. Only the end of an orderly stop takes it away: that is how the daemons of the projects tell one from a crash,
/// after which they go on starting it (`crate::share::Hidden`).
fn serve(daemon: &Daemon, run: &RunDir) -> Result<crate::Serving, String> {
    ctl::write_pid(run).map_err(|e| format!("writing the pid file: {e}"))?;
    daemon
        .serve()
        .map_err(|e| format!("serving {}: {e}", run.socket().display()))
}

fn refuse_if_running(run: &RunDir) -> Result<(), String> {
    if ctl::running(run) {
        return Err(format!(
            "a daemon already serves {}",
            run.socket().display()
        ));
    }
    Ok(())
}

#[path = "entry_load.rs"]
mod load;
pub use load::unnamed;
pub(crate) use load::{host_has_names, load, with_options};

#[cfg(debug_assertions)]
#[path = "entry_slow_start.rs"]
mod slow_start;
#[cfg(debug_assertions)]
pub use slow_start::SLOW_START_VAR;

#[path = "entry_running.rs"]
mod running;
pub(crate) use running::leftovers_said;

#[path = "entry_stack.rs"]
mod stacked;
use stacked::{stack, this_program};

#[path = "entry_labels.rs"]
mod labels;
use labels::labels;
// Only the container tests use it, and they run on Unix alone (container/mod.rs).
#[cfg(all(test, unix))]
pub(crate) use labels::speaks_http;
pub(crate) use labels::{
    at_ports, bound_ports, console_of, fronted_one, label, label_of, page_beside, serves_http,
};

#[cfg(test)]
mod tests {
    use super::info_of;
    use doze_config::model::Output;
    use doze_config::model::Unnamed;

    fn run_dir(tag: &str) -> (std::path::PathBuf, super::RunDir) {
        let dir = std::env::temp_dir().join(format!("dzd-lock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(std::fs::create_dir_all(dir.join("run")).is_ok());
        let run = super::RunDir::of(&dir);
        (dir, run)
    }

    /// A look at who holds the lock is not a holder: a second look at the same instant says nobody, even with a
    /// dead daemon's pid still written in the file, and a daemon starting at that instant still gets the lock.
    #[test]
    fn a_look_at_the_lock_is_never_taken_for_a_holder() {
        use crate::LockHolder;
        let (dir, run) = run_dir("look");
        let file = run.path().join("doze.daemon.lock");
        assert!(std::fs::write(&file, "4242 a-dead-daemons-mark\n").is_ok());
        assert_eq!(crate::lock_holder(&dir), LockHolder::Nobody);
        // Another look, held open: what `lock_holder` has for an instant.
        let looking = std::fs::File::open(&file).ok();
        assert!(
            looking
                .as_ref()
                .is_some_and(|l| l.try_lock_shared().is_ok())
        );
        assert_eq!(crate::lock_holder(&dir), LockHolder::Nobody);
        // A daemon starting meanwhile waits the moment out.
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(looking);
        });
        let held = super::daemon_lock(&run);
        assert!(held.is_ok(), "{held:?}");
        assert!(letting_go.join().is_ok());
        assert_eq!(crate::lock_holder(&dir), LockHolder::Unnamed);
        let config = dir.join("doze.hcl");
        assert!(
            held.as_ref()
                .is_ok_and(|h| super::name_holder(h, &config).is_ok())
        );
        let me = std::process::id();
        // Windows lets nobody else read a locked file, so what a holder says of itself is not known there.
        let read = |said| {
            if cfg!(windows) {
                LockHolder::Unnamed
            } else {
                said
            }
        };
        assert_eq!(
            crate::lock_holder(&dir),
            read(LockHolder::Named {
                pid: me,
                mark: doze_os::identity::mark(me)
            })
        );
        // Held by a daemon, a second one is refused, after its short wait.
        let second = super::daemon_lock(&run);
        assert!(second.is_err_and(|e| e.contains("another doze daemon is starting")));
        // A `down` stopping leftovers holds it too, and is nobody's daemon.
        assert!(
            held.as_ref()
                .is_ok_and(|h| super::write_holder(h, "down").is_ok())
        );
        assert_eq!(crate::lock_holder(&dir), read(LockHolder::Unknown));
        drop(held);
        // Free a moment later at most: a child another test is starting has a copy of the lock until its exec.
        let from = std::time::Instant::now();
        while crate::lock_holder(&dir) != LockHolder::Nobody {
            assert!(from.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One that crashed is started again, and that one cannot serve: it is no orderly stop, after which nobody would start
    /// the next one.
    #[tokio::test]
    async fn a_start_that_cannot_serve_does_not_pass_for_an_orderly_stop() {
        let (dir, run) = run_dir("mute");
        assert!(std::fs::write(run.pid_file(), "4242\n").is_ok());
        let engine = doze_engine::Engine::builder("s", &dir).build();
        let info = crate::StackInfo::default();
        // Nothing can listen where a folder is.
        let socket = dir.join("taken");
        assert!(std::fs::create_dir_all(socket.join("by-this")).is_ok());
        let daemon = engine.map(|e| crate::Daemon::at(e, Default::default(), info, socket));
        let served = daemon.is_ok_and(|d| super::serve(&d, &run).is_ok());
        assert!(!served);
        assert!(run.pid_file().exists(), "it reads as stopped in order");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `name`, at `port` of 127.0.0.1.
    fn fronted(name: &str, port: u16) -> super::Fronted {
        super::Fronted {
            name: name.into(),
            decl: doze_bind::Decl {
                name: name.into(),
                port: Some(port),
                routes: false,
                listeners: vec![doze_module_proto::msg::instance::Listener {
                    name: doze_module_proto::network::MAIN.into(),
                    tcp: true,
                    ..Default::default()
                }],
                default_port: 0,
                page: None,
                written: false,
            },
            app: true,
            localhost: Default::default(),
            domains: Vec::new(),
            cert: String::new(),
            key: String::new(),
            main_backend: doze_module_proto::msg::instance::Address::Tcp(String::new()),
        }
    }

    /// Another program has the port of each on 127.0.0.1. On a machine without names a database is there for want of a name, and
    /// is told so; an app is there because its doze.hcl says so, and so is every block with `names = false`.
    #[test]
    fn a_port_that_is_taken_is_said_with_names_where_they_would_help() {
        let held = [(); 2].map(|()| std::net::TcpListener::bind("127.0.0.1:0").unwrap());
        let [db, api] = held.each_ref().map(|l| l.local_addr().unwrap().port());
        let (dir, _) = run_dir("busy");
        let block = |name: &str, port: u16| doze_config::Instance {
            name: name.into(),
            enabled: true,
            port,
            spec: match name {
                "db" => doze_config::model::Spec::Container(Default::default()),
                _ => doze_config::model::Spec::Command(Default::default()),
            },
            ..doze_config::Instance::default()
        };
        let mut cfg = doze_config::Config {
            instances: vec![block("db", db), block("api", api)],
            ..doze_config::Config::default()
        };
        cfg.data_dir = dir.display().to_string();
        cfg.home = dir.display().to_string();
        let said = |cfg: &doze_config::Config| {
            let zone = super::Zone::for_config(cfg).unwrap();
            let fronted: Vec<_> = cfg
                .instances
                .iter()
                .map(|i| fronted(&i.name, i.port))
                .collect();
            let help = |name: &str| super::names_would_help(cfg, name);
            let (_, _, failed) = super::bind_all(&zone, &fronted, &dir.join("run"), help).unwrap();
            failed
                .into_iter()
                .map(|(name, why)| (name, why.contains("doze dns-setup")))
                .collect::<Vec<_>>()
        };
        for (unnamed, db) in [(Unnamed::NotSetUp, true), (Unnamed::SwitchedOff, false)] {
            cfg.defaults.unnamed = Some(unnamed);
            let want = [("db".to_owned(), db), ("api".to_owned(), false)];
            assert_eq!(said(&cfg), want, "{unnamed:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_stack_info_carries_the_outputs_in_declared_order() {
        let out = |name: &str, sensitive: bool| Output {
            reads: vec!["db".into()],
            name: name.into(),
            value: format!("v-{name}"),
            description: String::new(),
            sensitive,
        };
        let cfg = doze_config::Config {
            outputs: [out("b", false), out("a", true)]
                .into_iter()
                .map(|o| (o.name.clone(), o))
                .collect(),
            output_order: vec!["b".into(), "a".into()],
            ..doze_config::Config::default()
        };
        let info = info_of(&cfg, &doze_control::Build::default());
        let got: Vec<(&str, bool)> = info
            .outputs
            .iter()
            .map(|o| (o.name.as_str(), o.sensitive))
            .collect();
        assert_eq!(got, [("b", false), ("a", true)]);
    }
}
