//! Names (core plan D2; Go's `daemon/bindplan.go`, `domains.go`, `ingress.go`, `listeners.go`): this stack's place
//! in `.doze`, the zone every doze program on the machine shares.
//!
//! With `defaults { names = true }` the daemon takes its stack's name in the shared registry, then each instance it
//! fronts is `<name>.<stack>.doze`: claimed with an address of its own where the machine is set up for it (so two
//! stacks' databases both hold 5432), or resolving to 127.0.0.1 where it is not (then ports must differ). Where each
//! listener goes, its route names and what the module is told come from `doze-bind`'s plan; claiming, listening,
//! twinning and routing from its `bind`. An app's own domains are twinned onto its name, with the certificate the
//! person brought or one minted from the doze authority, which every process the stack runs is then told about. The
//! resolver and the front door are joined, not owned: whichever doze program holds them answers for all, and the network
//! daemon is the resolver's preferred holder.
//!
//! Without names everything is on 127.0.0.1 by port, as before: the same plan, with nothing claimed.

use crate::front::Fronted;
use doze_bind::{Addressing, Bound, ListenerPlan, Plan};
use doze_module_proto::msg::instance::Address;
use doze_names::{Lease, Name, Registry, StackLease};
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The owner this daemon signs the registry as (Go's: the same word, so either language's peers read it).
pub const OWNER: &str = "doze";

/// This stack in the zone.
pub struct Zone {
    reg: Registry,
    addressing: Addressing,
    stack: String,
    home: PathBuf,
    /// The project folder (absolute, symlinks resolved): the routes record keys projects by it.
    project: String,
    lease: Option<StackLease>,
    /// Per instance, which of its names another program holds (`"<host> is held by <owner> (pid <n>)"`).
    held: Mutex<BTreeMap<String, String>>,
    serving: Mutex<Option<Serving>>,
    /// Whether an app that looks a name up gets its address here ([`Zone::leads`]).
    leads: Leads,
    /// Whether this machine leads any name to doze, and what the last look said ([`Zone::look`]).
    routed: Routed,
    lost: AtomicBool,
    looked: Mutex<Option<Instant>>,
    /// `<stack>.doze`, exact, while this daemon serves: the front door's page of the stack's names.
    index: Mutex<Option<Lease>>,
}

impl std::fmt::Debug for Zone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Zone")
            .field("stack", &self.stack)
            .field("addressing", &self.addressing)
            .finish_non_exhaustive()
    }
}

/// Whether the machine leads a name to the address a registry has for it.
type Leads = Box<dyn Fn(&Registry, &str) -> bool + Send + Sync>;

/// How long what a look said counts.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// Whether the machine asks doze for its names at all.
type Routed = Box<dyn Fn() -> bool + Send + Sync>;

/// How long a name may take to lead here before it is said that it does not.
const LEADS_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

/// The resolver and the front door, while this daemon takes its turn at them.
struct Serving {
    resolver: doze_names::resolver::Resolver,
    door: doze_names::front_door::FrontDoor,
}

/// What binding one instance came to.
#[derive(Debug)]
pub enum BindError {
    /// Its own name is another program's: the stack does not start on top of it (Go's `claimAddress`).
    Held(String),
    /// A port something else listens on: said in the log, and the instance is not fronted.
    Busy(String),
    /// Anything else, said the same way.
    Other(String),
}

fn other(e: &doze_bind::Error, reg: &Registry) -> BindError {
    match &e.source {
        doze_names::Error::Io(io) if io.kind() == std::io::ErrorKind::AddrInUse => {
            let doors = [reg.ingress_holder(), reg.ingress_tls_holder()];
            let at = doors.iter().flatten().map(|h| h.target.as_str());
            BindError::Busy(front_door_has(e, at).unwrap_or_else(|| e.to_string()))
        }
        doze_names::Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
            BindError::Other(not_allowed(e).unwrap_or_else(|| e.to_string()))
        }
        _ => BindError::Other(e.to_string()),
    }
}

/// Why `e` could not listen, when its port is one of those that a system keeps from its users, and what does it.
fn not_allowed(e: &doze_bind::Error) -> Option<String> {
    let (host, port) = e.at.as_deref()?.rsplit_once(':')?;
    port.parse::<u16>().ok().filter(|p| *p < 1024)?;
    let set_up = match host.ends_with(".doze") {
        true => "Set this machine up for doze's names (doze doctor --fix), or give it",
        false => "Give it",
    };
    Some(format!(
        "{} cannot listen on {host}:{port}: this machine keeps the ports below 1024 from its users. {set_up} another port \
         (host_port = {} in a container)",
        e.instance,
        other_port(port)
    ))
}

/// The port that a web server gets instead of `port`.
fn other_port(port: &str) -> &'static str {
    if port == "443" { "8443" } else { "8080" }
}

/// Why `e` could not listen, when a front door (each of `doors`: where one listens) has the port at every address, its
/// name's too.
fn front_door_has<'a>(
    e: &doze_bind::Error,
    mut doors: impl Iterator<Item = &'a str>,
) -> Option<String> {
    let (host, port) = e.at.as_deref()?.rsplit_once(':')?;
    if !doors.any(|at| at.rsplit_once(':').is_some_and(|(_, p)| p == port)) {
        return None;
    }
    let other = other_port(port);
    Some(format!(
        "{} cannot listen on {host}:{port}: doze's own front door has port {port}, and only a web server with a .doze \
         name is reached through it. Give it another port (host_port = {other} in a container), and it is reached at \
         {host}:{other}",
        e.instance
    ))
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::Held(s) | BindError::Busy(s) | BindError::Other(s) => f.write_str(s),
        }
    }
}

impl Zone {
    /// The zone for a loaded config: joined (the stack's name claimed) when names are on, else a handle that claims
    /// nothing. Refuses a reserved stack name and one another project holds, as Go did, and the name the
    /// addresses of shared containers use, names on or off, but for doze's own daemon that runs them.
    pub fn for_config(cfg: &doze_config::Config) -> Result<Zone, String> {
        let home = PathBuf::from(&cfg.home);
        let stack = cfg.stack();
        let reg = Registry::open(&home, OWNER);
        let project = project_dir(cfg);
        doze_config::validate::stack_name(cfg).map_err(|e| e.to_string())?;
        if !cfg.defaults.names {
            return Ok(Zone::new(reg, Addressing::Off, stack, home, project, None));
        }
        let lease = reg.claim_stack(&stack, &project).map_err(|e| match e {
            doze_names::Error::StackTaken { dir, pid, .. } => {
                name_taken(&stack, &project, &dir, pid)
            }
            e => e.to_string(),
        })?;
        let addressing = if doze_names::zone_usable(&home, reg.net()) {
            crate::say::say(format_args!(
                "names: each service has an address of its own, sharing canonical ports"
            ));
            Addressing::Own
        } else {
            Addressing::Shared
        };
        Ok(Zone::new(
            reg,
            addressing,
            stack,
            home,
            project,
            Some(lease),
        ))
    }

    fn new(
        reg: Registry,
        addressing: Addressing,
        stack: String,
        home: PathBuf,
        project: String,
        lease: Option<StackLease>,
    ) -> Zone {
        Zone {
            reg,
            addressing,
            stack,
            home,
            project,
            lease,
            held: Mutex::default(),
            serving: Mutex::default(),
            leads: Box::new(|reg, host| {
                doze_names::settle::system_leads_here(reg, host, LEADS_WITHIN)
            }),
            routed: Box::new(|| {
                // A test's home is not the machine's, which says nothing for it.
                doze_os::guard::kept_from_the_machine()
                    || doze_names::trust_store::domain_routed(doze_names::SUFFIX).0
            }),
            lost: AtomicBool::new(false),
            looked: Mutex::default(),
            index: Mutex::default(),
        }
    }

    /// A zone with names off (tests, and stacks built in code).
    pub fn off(home: &Path) -> Zone {
        let reg = Registry::open(home, OWNER);
        Zone::new(
            reg,
            Addressing::Off,
            String::new(),
            home.to_path_buf(),
            String::new(),
            None,
        )
    }

    /// Every name leads here when `leads` says so.
    #[cfg(test)]
    pub(crate) fn given_leading(
        home: &Path,
        stack: &str,
        addressing: Addressing,
        leads: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Zone {
        Zone {
            leads: Box::new(move |_, _| leads()),
            ..Zone::given(home, stack, addressing)
        }
    }

    /// A zone of a test: the registry of `home` alone, with `addressing` as if the machine had it.
    #[cfg(test)]
    pub(crate) fn given(home: &Path, stack: &str, addressing: Addressing) -> Zone {
        let net = doze_names::pool::TRANSLATED_LOOPBACK;
        let reg = Registry::open(home, OWNER).with_net(net);
        let project = home.to_string_lossy().into_owned();
        Zone::new(
            reg,
            addressing,
            stack.into(),
            home.to_path_buf(),
            project,
            None,
        )
    }

    /// Whether an app on this machine that looks `host` up gets its address here. Not on a machine that was never set up for
    /// doze's names, or whose names service does not answer. Blocks, for seconds at worst.
    pub(crate) fn leads(&self, host: &str) -> bool {
        (self.leads)(&self.reg, host)
    }

    pub fn addressing(&self) -> Addressing {
        self.addressing
    }

    /// Looks whether this machine asks doze for names at all: they may have been taken away since this daemon started, or
    /// were never set up. Whether that changed. Blocks, for a moment.
    pub(crate) fn look(&self) -> bool {
        {
            // Asked of another program on Linux: not by everybody who reads the state at once.
            let mut looked = crate::lock(&self.looked);
            if looked.is_some_and(|at: Instant| at.elapsed() < LOOK_AGAIN) {
                return false;
            }
            *looked = Some(Instant::now());
        }
        let lost = self.addressing.named() && !(self.routed)();
        self.lost.swap(lost, Ordering::Relaxed) != lost
    }

    /// What the last look said: names lead nowhere here.
    pub(crate) fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// The next [`Self::look`] looks, however short ago the last was.
    #[cfg(all(test, unix))]
    pub(crate) fn look_again(&self) {
        *crate::lock(&self.looked) = None;
    }

    /// The machine asks doze for names when `routed` says so.
    #[cfg(all(test, unix))]
    pub(crate) fn routed_by(self, routed: impl Fn() -> bool + Send + Sync + 'static) -> Zone {
        Zone {
            routed: Box::new(routed),
            ..self
        }
    }

    /// The shared registry.
    pub fn registry(&self) -> &Registry {
        &self.reg
    }

    /// Where each fronted instance goes; every mistake at once, each naming what is involved.
    pub fn plan(&self, fronted: &[Fronted]) -> Result<Plan, String> {
        let decls: Vec<doze_bind::Decl> = fronted.iter().map(|f| f.decl.clone()).collect();
        doze_bind::plan(&self.stack, &decls, self.addressing).map_err(|errs| errs.join("\n"))
    }

    /// What `f`'s module is told, from the plan alone (the same whether or not binding it works).
    pub fn grant(&self, plan: &Plan, f: &Fronted, run_dir: &Path) -> crate::planners::Grant {
        let Some(i) = plan.instances.iter().find(|i| i.name == f.name) else {
            return crate::planners::Grant::default();
        };
        crate::planners::Grant {
            host: i.host.clone().unwrap_or_default(),
            listeners: i
                .listeners
                .iter()
                .map(|l| {
                    (
                        l.name.clone(),
                        i.granted(l, backend_of(f, &i.name, l, run_dir)),
                    )
                })
                .keyed(),
        }
    }

    /// Claims, listens and routes one instance of `plan`. `run_dir` is the stack's run folder (a listener's socket
    /// backend is made in it).
    pub fn bind(&self, plan: &Plan, f: &Fronted, run_dir: &Path) -> Result<Bound, BindError> {
        let one = plan.only(&f.name);
        let backend = |inst: &str, l: &ListenerPlan| backend_of(f, inst, l, run_dir);
        let first = doze_bind::bind(&one, &self.reg, &backend);
        let bound = match first {
            Ok(b) => b,
            Err(e) => match &e.source {
                doze_names::Error::Held { host, pid, owner } => {
                    let who = format!("{host} is held by {owner} (pid {pid})");
                    if self.addressing == Addressing::Own {
                        return Err(BindError::Held(e.to_string()));
                    }
                    // On a shared address a lost name is not fatal (Go's `noteHeld`): the instance is reached by port.
                    crate::say::say(format_args!("names: {who}"));
                    self.note_held(&f.name, who);
                    let off = Plan {
                        addressing: Addressing::Off,
                        ..one.clone()
                    };
                    doze_bind::bind(&off, &self.reg, &backend).map_err(|e| other(&e, &self.reg))?
                }
                _ => return Err(other(&e, &self.reg)),
            },
        };
        if let Some(i) = bound.instances.get(&f.name) {
            for h in &i.held {
                crate::say::say(format_args!("names: {h}"));
                self.note_held(&f.name, h.clone());
            }
            for m in &i.moved {
                crate::say::say(format_args!("{}: {m}", f.name));
            }
            for (l, b) in &i.listeners {
                if !b.granted.hosts.is_empty() {
                    crate::say::say(format_args!(
                        "front door: http://{} → {} ({l})",
                        b.granted.hosts.join(", http://"),
                        b.target
                    ));
                }
            }
        }
        Ok(bound)
    }

    /// Whether `port` of 127.0.0.1 is the front door's, as at every other address.
    pub(crate) fn front_door_takes(&self, port: u16) -> bool {
        self.addressing.named() && self.reg.front_door_takes(port)
    }

    /// Twins an app's own domains onto its name (`dev.acme.com` resolves where the app's name does and the front
    /// door sends it to the same listener), with the certificate the person brought. A domain another stack holds is
    /// said and skipped.
    pub fn domains(&self, f: &Fronted, bound: &Bound) -> Vec<Lease> {
        let mut out = Vec::new();
        let Some(i) = bound.instances.get(&f.name) else {
            return out;
        };
        let (Some(lease), Some(main)) =
            (&i.lease, i.listeners.get(doze_module_proto::network::MAIN))
        else {
            return out;
        };
        for d in &f.domains {
            let twin = match lease.twin(&Name::domain(d)) {
                Ok(t) => t,
                Err(doze_names::Error::Held { host, pid, owner }) => {
                    let who = format!("{host} is held by {owner} (pid {pid})");
                    crate::say::say(format_args!("domains: {who}"));
                    self.note_held(&f.name, who);
                    continue;
                }
                Err(e) => {
                    crate::say::say(format_args!("domains: could not register {d}: {e}"));
                    continue;
                }
            };
            if let Err(e) = twin.route(&main.target) {
                crate::say::say(format_args!("domains: {d}: {e}"));
            }
            if !f.cert.is_empty()
                && let Err(e) = twin.certificate(&f.cert, &f.key)
            {
                crate::say::say(format_args!("domains: {d}: {e}"));
            }
            let shown = if doze_names::domains::wildcard(d) {
                format!("*.{}", doze_names::domains::route_domain(d))
            } else {
                d.clone()
            };
            crate::say::say(format_args!("front door: https://{shown} → {}", f.name));
            out.push(twin);
        }
        out
    }

    /// Records the stack's declared domains (so a route no stack declares any more is pruned at the next `doze
    /// trust`).
    pub fn record_domains(&self, domains: &[String]) {
        if !self.addressing.named() {
            return;
        }
        let routes = doze_names::routes::Routes::open(&self.home);
        if let Err(e) = routes.record(&self.project, domains) {
            crate::say::say(format_args!("domains: could not record them: {e}"));
        }
    }

    /// Joins the resolver and the front door (names on only): this daemon answers for the whole zone while it holds
    /// them, and stands by while another program does. It stands back from the resolver for the network daemon serving
    /// this home, and hands back what it took while that daemon was away (`doze_names::prefer`).
    pub fn serve(&self) {
        if !self.addressing.named() {
            return;
        }
        let log: doze_names::resolver::Log =
            std::sync::Arc::new(|line| crate::say::say(format_args!("{line}")));
        let mut rc = doze_names::resolver::ResolverConfig::from_registry(&self.reg);
        rc.log = log.clone();
        let addr = rc.addr.clone();
        rc.prefer = Some(std::sync::Arc::new(doze_names::prefer::Prefer::for_home(
            &self.home, &addr,
        )));
        let resolver = doze_names::resolver::serve(rc);
        let mut fc = doze_names::front_door::FrontConfig::for_zone(
            &self.reg,
            &doze_names::ca::ca_dir(&self.home),
        );
        fc.log = log;
        let door = doze_names::front_door::serve(fc);
        crate::settle::serving(&self.reg);
        self.hold_index();
        crate::say::say(format_args!(
            "names: *.{}.{} (zone on {addr})",
            doze_names::label(&self.stack),
            doze_names::SUFFIX
        ));
        *crate::lock(&self.serving) = Some(Serving { resolver, door });
    }

    /// Holds `<stack>.doze`, exact: the front door answers it with a page of this stack's names, and a name nobody
    /// holds under it stays unknown.
    fn hold_index(&self) {
        let name = Name {
            host: format!("{}.{}", doze_names::label(&self.stack), doze_names::SUFFIX),
            tier: doze_names::Tier::Qualified,
        };
        let lease = match self.addressing {
            Addressing::Own => self.reg.claim(&name),
            _ => self.reg.claim_at(&name, std::net::Ipv4Addr::LOCALHOST),
        };
        match lease.and_then(|l| l.exact().map(|()| l)) {
            Ok(l) => *crate::lock(&self.index) = Some(l),
            Err(e) => crate::say::say(format_args!("names: {}: {e}", name.host)),
        }
    }

    /// Leaves the stack's names resolving while it is down (`Registry::park`), so a client that asks between a
    /// `doze down` and the next `up` gets the address the name will have again (its connection refused meanwhile),
    /// never a "no such name" a cache may hold on to. Called as the daemon stops, before its names are released.
    pub fn park(&self) {
        if !self.addressing.named() {
            return;
        }
        if let Some(index) = crate::lock(&self.index).take() {
            let _ = index.release();
        }
        match self.reg.park() {
            Ok(0) => {}
            Ok(n) => crate::say::say(format_args!(
                "names: {n} name{} kept resolving while the stack is down",
                if n == 1 { "" } else { "s" }
            )),
            Err(e) => crate::say::say(format_args!(
                "names: could not keep the names resolving: {e}"
            )),
        }
    }

    /// Leaves the resolver and the front door to the other programs, and gives the stack's name back.
    pub async fn close(&self) {
        let serving = crate::lock(&self.serving).take();
        if let Some(s) = serving {
            s.door.close().await;
            s.resolver.close().await;
        }
        if let Some(l) = &self.lease {
            let _ = l.release();
        }
    }

    pub(crate) fn note_held(&self, instance: &str, who: String) {
        crate::lock(&self.held).insert(instance.to_owned(), who);
    }

    /// Which of `instance`'s names another program holds, said for status and doctor.
    pub fn held(&self, instance: &str) -> Option<String> {
        crate::lock(&self.held).get(instance).cloned()
    }

    pub(crate) fn forget(&self, instance: &str) {
        crate::lock(&self.held).remove(instance);
    }

    /// The names registry read once (names on): the URLs of a snapshot of views come from one read.
    pub fn peek(&self) -> Option<doze_names::Peek> {
        self.addressing.named().then(|| self.reg.peek())
    }

    /// Each change to the names registry (names on, where the system can say): when a view's URL may have moved.
    pub fn changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.addressing
            .named()
            .then(|| self.reg.changes())
            .flatten()
    }
}

/// Where the engine listens for one listener: the main listener's as decided for the instance (a module's socket file
/// or a loopback port), another's a socket file in its run folder named for the listener (Go's `<listener>.sock`),
/// or a loopback port chosen at each start where the engine cannot listen on a socket or the path is too long. A page is
/// where its program serves it.
fn backend_of(f: &Fronted, inst: &str, l: &ListenerPlan, run_dir: &Path) -> Address {
    if l.name == doze_module_proto::network::MAIN {
        return f.main_backend.clone();
    }
    if let Some(page) = &l.page {
        return Address::Tcp(page.at.clone());
    }
    let any = Address::Tcp(doze_engine::modules::ANY_LOOPBACK.into());
    if l.tcp_backend || !cfg!(unix) {
        return any;
    }
    let p = run_dir.join(inst).join(format!("{}.sock", l.name));
    let p = p.to_string_lossy().into_owned();
    if p.len() < crate::planners::SOCKET_PATH_MAX {
        Address::Unix(p)
    } else {
        any
    }
}

/// That the project in `dir` runs under the stack name `stack`, and how the one in `here` gets its own.
fn name_taken(stack: &str, here: &str, dir: &str, pid: u32) -> String {
    let taken = format!("stack name {stack:?} is already in use by {dir} (daemon pid {pid})");
    match crate::worktree::own_name(stack, Path::new(here), Path::new(dir)) {
        Some(how) => format!("{taken}. {how}"),
        None => {
            format!("{taken} — set a unique `stack = \"…\"` in this project's doze.hcl")
        }
    }
}

/// The folder doze.hcl is in, absolute and with symlinks resolved (Go's `projectDir`).
fn project_dir(cfg: &doze_config::Config) -> String {
    let dir = PathBuf::from(&cfg.dir);
    std::fs::canonicalize(&dir)
        .unwrap_or(dir)
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
#[path = "names_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
