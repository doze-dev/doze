//! The daemon's front: for each instance doze sits in front of, a listener on every port it has, where
//! [`crate::names`] put it (its own address, or 127.0.0.1). A connection wakes the instance (and so what it needs),
//! is counted as a holder while it lasts, and is spliced to wherever the engine says the instance is reached: its
//! main listener to the engine's endpoint, another listener (a console, a schema registry) to the backend its module
//! was granted for it, a service's web page (doze.hcl `console`) to where its program serves it. A module that takes
//! its clients itself (`wire.accept`) is handed the connection instead, and wakes it and counts it through the host's
//! callbacks.

use crate::answers::Answers;
use crate::door::{Door, Entered};
use crate::gate::{Gates, Pass};
use crate::names::{BindError, Zone};
use doze_bind::{Bound, Decl, Plan};
use doze_engine::{Cause, Engine};
use doze_module_host::{BoxFuture, Running};
use doze_module_proto::msg::console::WireAccept;
use doze_module_proto::msg::instance::{Address, Transport};
use doze_module_proto::network::MAIN;
use doze_names::Lease;
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// One instance doze fronts, as the plan needs it.
#[derive(Debug, Clone)]
pub struct Fronted {
    pub name: String,
    /// Its listeners and port, for [`doze_bind::plan`].
    pub decl: Decl,
    /// An app, a service or a container doze fronts (not a module).
    pub app: bool,
    /// doze.hcl fixes a 127.0.0.1 port for it: an app's or a service's `port` (`localhost:3000`, from habit), a
    /// container's `host_port`. With an address of its own it is then also on 127.0.0.1 at that port, when nothing
    /// else has it. A container without `host_port` is reached by its name only: a stack never takes a 127.0.0.1 port
    /// its doze.hcl did not ask for, so which stack starts first decides nothing (docs/addresses.md). A
    /// shared container's is the port that projects were told while there were no names. By listener: a container's
    /// `port` blocks may each have one.
    pub localhost: BTreeMap<String, u16>,
    /// Its own domains (`dev.acme.com`), and the certificate the person brought for them.
    pub domains: Vec<String>,
    pub cert: String,
    pub key: String,
    /// Where the engine listens for its main listener (a module's socket file or a loopback port chosen at each start;
    /// an app's is the engine's to choose).
    pub main_backend: Address,
}

/// A module that takes a connection itself, and what it is told with it.
#[derive(Debug)]
pub struct Wire {
    pub module: Arc<Running>,
    pub accept: WireAccept,
}

/// What the front asks of the daemon about a connection.
pub trait Targets: Send + Sync {
    /// Where `listener` (not the main one) of an awake instance is reached.
    fn listener(&self, instance: &str, listener: &str) -> Option<String>;
    /// The module that takes `instance`'s main-listener connections itself, if it does.
    fn wire<'a>(&'a self, instance: &'a str) -> BoxFuture<'a, Option<Wire>>;
    /// Before a connection wakes `instance`: a container block's instance brought to the engine's phase as last heard.
    fn align<'a>(&'a self, instance: &'a str) -> BoxFuture<'a, ()> {
        let _ = instance;
        Box::pin(async {})
    }
    /// What is to be done once the program of `instance` has answered a client, when that is news of it (a container whose
    /// first start is not finished).
    fn answered(&self, instance: &str) -> Option<Box<dyn FnOnce() + Send>> {
        let _ = instance;
        None
    }
}

/// The listeners, open. Dropping it does not close them; [`Front::close`] does. Instances added at run time get
/// theirs with [`Front::add`]; a removed one's close with [`Front::remove`].
pub struct Front {
    shared: Arc<Shared>,
    zone: Arc<Zone>,
    open: Mutex<BTreeMap<String, Opened>>,
    /// What could not be opened with its stack, its address being something else's ([`Front::reopen`]).
    shut: Mutex<BTreeMap<String, Fronted>>,
    /// One reopening at a time: a second one would find the first one's listener on the port.
    reopening: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for Front {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Front")
            .field("zone", &self.zone)
            .finish_non_exhaustive()
    }
}

pub(crate) struct Shared {
    /// Whether connections are taken yet. Until then they wait in the listeners, which are bound: nobody is refused.
    takes: watch::Sender<bool>,
    /// Every connection comes in through it.
    pub(crate) door: Door,
    /// And then through its instance's, if it has one.
    pub(crate) gates: Gates,
    pub(crate) engine: Engine,
    pub(crate) targets: OnceLock<Arc<dyn Targets>>,
}

impl Shared {
    /// Comes back once connections are taken.
    pub(crate) async fn taking(&self) {
        let _ = self.takes.subscribe().wait_for(|takes| *takes).await;
    }

    /// The wake of `name` for a connection that has `pass`: decided on what the containers engine has a container block
    /// doing, then the stack's engine asked. The container that answers is the one that `pass` is for from then on.
    pub(crate) async fn wake(
        &self,
        name: &str,
        pass: &mut Pass,
    ) -> Result<doze_engine::Endpoint, doze_engine::Error> {
        loop {
            pass.wakes();
            if let Some(t) = self.targets.get() {
                t.align(name).await;
            }
            let at = self.engine.wake(name, Cause::Connection).await?;
            // One that had to be made is asked again, and answers at once.
            if pass.same_one() {
                return Ok(at);
            }
        }
    }
}

/// One instance's listeners while they serve.
struct Opened {
    tasks: Vec<JoinHandle<()>>,
    /// Its names and sockets; dropped (released, closed) with it. Domains go first: they are twins of its name.
    domains: Vec<Lease>,
    _bound: Bound,
    /// Where clients reach its main listener (the name's address and port).
    endpoint: String,
    /// An app with an address of its own that could not also have 127.0.0.1 at its port.
    name_only: bool,
    /// `127.0.0.1:<port>` of each listener that doze has there (its address with names off, or its fixed port beside
    /// its own address).
    localhost: BTreeMap<String, String>,
    /// The public port each of its listeners was bound to (it may not be the planned one).
    ports: BTreeMap<String, u16>,
}

impl Drop for Opened {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        for l in self.domains.iter().rev() {
            let _ = l.release();
        }
    }
}

impl Front {
    /// A front with nothing open yet, for `engine`, its names in `zone`.
    pub fn new(engine: &Engine, zone: Arc<Zone>) -> Front {
        Front {
            shared: Arc::new(Shared {
                takes: watch::Sender::new(true),
                door: Door::default(),
                gates: Gates::default(),
                engine: engine.clone(),
                targets: OnceLock::new(),
            }),
            zone,
            open: Mutex::default(),
            shut: Mutex::default(),
            reopening: tokio::sync::Mutex::default(),
        }
    }

    /// Opens every instance `bound` (bound when its stack was assembled), and joins the zone's resolver and front
    /// door. No connection is taken before [`Front::take`].
    pub fn open(
        engine: &Engine,
        zone: Arc<Zone>,
        fronted: &[Fronted],
        mut bound: BTreeMap<String, Bound>,
    ) -> Front {
        let front = Front::new(engine, zone);
        front.shared.takes.send_replace(false);
        for f in fronted {
            if let Some(b) = bound.remove(&f.name) {
                front.serve(f, b);
            } else {
                crate::lock(&front.shut).insert(f.name.clone(), f.clone());
            }
        }
        front.zone.serve();
        front
    }

    /// Takes connections from now on, those that wait already first.
    pub fn take(&self) {
        self.shared.takes.send_replace(true);
    }

    /// Where the daemon answers what a connection needs (module listeners, hand-offs). Once.
    pub fn set_targets(&self, t: Arc<dyn Targets>) {
        let _ = self.shared.targets.set(t);
    }

    /// What every connection comes in through.
    pub fn door(&self) -> &Door {
        &self.shared.door
    }

    /// Whether connections go through, by instance.
    pub fn gates(&self) -> &Gates {
        &self.shared.gates
    }

    /// The zone the listeners are in.
    pub fn zone(&self) -> &Arc<Zone> {
        &self.zone
    }

    /// Serves an instance whose listeners are bound.
    pub fn serve(&self, f: &Fronted, bound: Bound) {
        let Some(inst) = bound.instances.get(&f.name) else {
            return;
        };
        let mut tasks = Vec::new();
        let mut endpoint = String::new();
        for (l, b) in &inst.listeners {
            if l == MAIN {
                endpoint = b.public.to_string();
            }
            let (six, six_udp) = &b.beside;
            for s in b.socket.iter().chain(six) {
                match tokio_listener(s) {
                    Ok(t) => tasks.push(self.accept(&f.name, To::of(f, l, b), t)),
                    Err(e) => crate::say::say(format_args!("front {}: {l}: {e}", f.name)),
                }
            }
            for s in b.udp.iter().chain(six_udp) {
                match crate::front_udp::serve(&self.shared, &f.name, l, s) {
                    Ok(t) => tasks.push(t),
                    Err(e) => crate::say::say(format_args!("front {}: {l} (UDP): {e}", f.name)),
                }
            }
        }
        let (localhost, name_only) = self.beside_names(f, inst, &mut tasks);
        let domains = self.zone.domains(f, &bound);
        let ports = crate::entry::bound_ports(inst);
        let opened = Opened {
            tasks,
            domains,
            _bound: bound,
            endpoint,
            name_only,
            localhost,
            ports,
        };
        crate::lock(&self.open).insert(f.name.clone(), opened);
    }

    /// Where doze has each listener of `f` on 127.0.0.1, those that doze.hcl wants there beside its name now among them;
    /// and whether the main one could not be.
    fn beside_names(
        &self,
        f: &Fronted,
        inst: &doze_bind::BoundInstance,
        tasks: &mut Vec<JoinHandle<()>>,
    ) -> (BTreeMap<String, String>, bool) {
        let own = inst.listeners.iter().map(|(l, b)| (l, b.public));
        let mut localhost: BTreeMap<String, String> = own
            .filter(|(_, a)| a.ip() == std::net::IpAddr::from(doze_bind::LOOPBACK))
            // There the front door answers, by name.
            .filter(|(_, a)| !self.zone.front_door_takes(a.port()))
            .map(|(l, a)| (l.clone(), a.to_string()))
            .keyed();
        let mut name_only = false;
        for (listener, port) in f.localhost.iter().filter(|_| f.app) {
            let local = SocketAddr::from((doze_bind::LOOPBACK, *port));
            if localhost.get(listener) == Some(&local.to_string()) {
                continue;
            }
            match self.on_loopback((&f.name, listener), carries(&f.decl, listener), local) {
                Ok(also) => {
                    tasks.extend(also);
                    localhost.insert(listener.clone(), local.to_string());
                }
                Err((_, at)) => {
                    let main = listener == MAIN;
                    name_only |= main;
                    let which = match main {
                        true => f.name.clone(),
                        false => format!("{}: port {listener:?}", f.name),
                    };
                    crate::say::say(format_args!(
                        "{which}: {at} is taken, so it is reachable by name only"
                    ));
                }
            }
        }
        (localhost, name_only)
    }

    /// Clients of a listener of an instance taken at `local` too, and at `::1` beside it: both, or neither, with the one that
    /// could not be had.
    fn on_loopback(
        &self,
        (name, listener): (&str, &str),
        carries: Transport,
        local: SocketAddr,
    ) -> Result<Vec<JoinHandle<()>>, (std::io::Error, SocketAddr)> {
        let port = local.port();
        let here = |e| (e, local);
        let beside = |e| (e, doze_bind::localhost::beside(port));
        let tcp = match carries.tcp() {
            true if self.zone.front_door_takes(local.port()) => {
                return Err(here(std::io::ErrorKind::AddrInUse.into()));
            }
            true => (
                Some(std::net::TcpListener::bind(local).map_err(here)?),
                doze_bind::localhost::tcp(port).map_err(beside)?,
            ),
            false => (None, None),
        };
        let udp = match carries.udp() {
            true => (
                Some(std::net::UdpSocket::bind(local).map_err(here)?),
                doze_bind::localhost::udp(port).map_err(beside)?,
            ),
            false => (None, None),
        };
        let mut tasks = Vec::new();
        for l in tcp.0.iter().chain(&tcp.1) {
            let l = tokio_listener(l).map_err(here)?;
            tasks.push(self.accept(name, To::Listener(listener.into()), l));
        }
        for s in udp.0.iter().chain(&udp.1) {
            match crate::front_udp::serve(&self.shared, name, listener, s) {
                Ok(t) => tasks.push(t),
                Err(e) => {
                    tasks.iter().for_each(JoinHandle::abort);
                    return Err(here(e));
                }
            }
        }
        Ok(tasks)
    }

    /// From now on `listener` of `name`, which has an address of its own, is on 127.0.0.1 at `port` too.
    pub(crate) fn beside(
        &self,
        (name, listener): (&str, &str),
        carries: Transport,
        port: u16,
    ) -> std::io::Result<()> {
        let local = SocketAddr::from((doze_bind::LOOPBACK, port));
        let also = self.on_loopback((name, listener), carries, local);
        let also = also.map_err(|(e, _)| e)?;
        let mut open = crate::lock(&self.open);
        let Some(o) = open.get_mut(name) else {
            also.iter().for_each(JoinHandle::abort);
            return Err(std::io::ErrorKind::NotFound.into());
        };
        o.tasks.extend(also);
        o.localhost.insert(listener.to_owned(), local.to_string());
        Ok(())
    }

    fn accept(&self, name: &str, to: To, l: TcpListener) -> JoinHandle<()> {
        doze_os::task::spawn(accept(self.shared.clone(), name.to_owned(), to, l))
    }

    /// Binds and serves one more instance (added at run time). A listener just closed by a remove is let go once its
    /// task is dropped: an address in use is tried again for half a second. The error names the instance and the
    /// address.
    pub async fn add(&self, f: &Fronted, run_dir: &Path) -> Result<(), String> {
        let plan: Plan = self.zone.plan(std::slice::from_ref(f))?;
        let mut tries = 0;
        let bound = loop {
            match self.zone.bind(&plan, f, run_dir) {
                Ok(b) => break b,
                Err(BindError::Busy(_)) if tries < 10 => {
                    tries += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                Err(e) => return Err(e.to_string()),
            }
        };
        self.serve(f, bound);
        Ok(())
    }

    /// Tries what could not be opened again: each with how it went. One that opened is not tried any more.
    pub(crate) async fn reopen(&self, run_dir: &Path) -> Vec<(String, Result<(), String>)> {
        let _one = self.reopening.lock().await;
        let shut: Vec<Fronted> = crate::lock(&self.shut).values().cloned().collect();
        let mut tried = Vec::new();
        for f in shut {
            let went = self.add(&f, run_dir).await;
            if went.is_ok() {
                crate::lock(&self.shut).remove(&f.name);
            }
            tried.push((f.name, went));
        }
        tried
    }

    /// Closes one instance's listeners and gives its names back (it was removed); its open connections end on their
    /// own.
    pub fn remove(&self, name: &str) {
        crate::lock(&self.shut).remove(name);
        let gone = crate::lock(&self.open).remove(name);
        drop(gone);
        self.zone.forget(name);
    }

    /// Closes every listener and gives every name back (open connections end with the runtime). The zone's resolver
    /// and front door are left with [`Zone::close`].
    pub fn close(&self) {
        let all = std::mem::take(&mut *crate::lock(&self.open));
        drop(all);
    }

    /// Where clients reach `name`'s main listener, if doze fronts it.
    pub fn endpoint(&self, name: &str) -> Option<String> {
        crate::lock(&self.open)
            .get(name)
            .map(|o| o.endpoint.clone())
    }

    /// The port each of `name`'s listeners was bound to, by listener name.
    pub fn ports(&self, name: &str) -> BTreeMap<String, u16> {
        crate::lock(&self.open)
            .get(name)
            .map(|o| o.ports.clone())
            .unwrap_or_default()
    }

    /// `127.0.0.1:<port>` when doze listens there for `name`'s main listener; empty when it does not.
    pub fn localhost(&self, name: &str) -> String {
        self.localhosts(name).remove(MAIN).unwrap_or_default()
    }

    /// The same of each of its listeners that is there, by listener name.
    pub fn localhosts(&self, name: &str) -> BTreeMap<String, String> {
        crate::lock(&self.open)
            .get(name)
            .map(|o| o.localhost.clone())
            .unwrap_or_default()
    }

    /// Which instance doze listens for on 127.0.0.1 at `port`, if one.
    pub fn on_localhost(&self, port: u16) -> Option<String> {
        let want = format!("{}:{port}", doze_bind::LOOPBACK);
        crate::lock(&self.open)
            .iter()
            .find(|(_, o)| o.localhost.values().any(|at| *at == want))
            .map(|(n, _)| n.clone())
    }

    /// Whether `name` could be given only its name, not also 127.0.0.1.
    pub fn name_only(&self, name: &str) -> bool {
        crate::lock(&self.open)
            .get(name)
            .is_some_and(|o| o.name_only)
    }
}

/// What `listener` of `d` carries.
fn carries(d: &Decl, listener: &str) -> Transport {
    let its = d.listeners.iter().find(|l| l.name == listener);
    its.map(|l| l.transport).unwrap_or_default()
}

/// A tokio listener on a duplicate of `s` (the original stays with its lease and forwarding).
fn tokio_listener(s: &std::net::TcpListener) -> std::io::Result<TcpListener> {
    let l = s.try_clone()?;
    l.set_nonblocking(true)?;
    TcpListener::from_std(l)
}

/// What a listener's connections are for.
#[derive(Debug, Clone)]
enum To {
    /// One of the instance's listeners, by its name.
    Listener(String),
    /// The web page that its program serves by itself, there.
    Page(String),
}

impl To {
    /// What `f`'s listener `name`, bound as `b`, is for.
    fn of(f: &Fronted, name: &str, b: &doze_bind::BoundListener) -> To {
        if name == doze_bind::PAGE && f.decl.page.is_some() {
            To::Page(dial(&b.granted.backend))
        } else {
            To::Listener(name.to_owned())
        }
    }

    /// Where that is for the instance `name`, awake at `main`; one nobody knows is said.
    fn backend(
        &self,
        name: &str,
        main: doze_engine::Endpoint,
        targets: Option<&dyn Targets>,
    ) -> Option<String> {
        match self {
            To::Page(at) => Some(at.clone()),
            To::Listener(l) if l == MAIN => Some(main.backend),
            To::Listener(l) => {
                let at = targets.and_then(|t| t.listener(name, l));
                if at.is_none() {
                    crate::say::say(format_args!(
                        "front {name}: its {l} listener has no backend"
                    ));
                }
                at
            }
        }
    }

    /// How long what is connected to may take to open once its instance is ready. That is when the instance's port is,
    /// which says nothing of a page beside it: whoever wakes the instance by its page would be told nobody is there.
    fn opens_within(&self) -> std::time::Duration {
        match self {
            To::Listener(_) => std::time::Duration::ZERO,
            To::Page(_) => std::time::Duration::from_secs(10),
        }
    }
}

async fn accept(shared: Arc<Shared>, name: String, to: To, l: TcpListener) {
    shared.taking().await;
    loop {
        match l.accept().await {
            Ok((conn, peer)) => {
                // Counted before anything else is done, so no connection is ever between the two.
                let Some(inside) = shared.door.enter() else {
                    doze_os::task::spawn(hang_up(conn));
                    continue;
                };
                doze_os::task::spawn(connection(
                    shared.clone(),
                    name.clone(),
                    to.clone(),
                    (conn, peer),
                    inside,
                ));
            }
            Err(err) => {
                crate::say::say(format_args!("front {name}: accept: {err}"));
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
    }
}

async fn connection(
    shared: Arc<Shared>,
    name: String,
    to: To,
    (conn, peer): (TcpStream, SocketAddr),
    _inside: Entered,
) {
    let Some(mut pass) = shared.gates.arrive(&name) else {
        return hang_up(conn).await;
    };
    let targets = shared.targets.get().cloned();
    if matches!(&to, To::Listener(l) if l == MAIN)
        && let Some(t) = &targets
        && let Some(w) = t.wire(&name).await
    {
        let handed = conn.into_std().and_then(|c| {
            c.set_nonblocking(false)?;
            Ok(c)
        });
        match handed {
            Ok(c) => {
                if let Err(e) = w.module.wire_accept(c, &w.accept).await {
                    crate::say::say(format_args!(
                        "front {name}: the hand-off of a connection from {peer} failed: {e}"
                    ));
                }
            }
            Err(e) => crate::say::say(format_args!("front {name}: {e}")),
        }
        return;
    }
    let ep = match shared.wake(&name, &mut pass).await {
        Ok(ep) => ep,
        Err(err) => {
            crate::say::say(format_args!(
                "front {name}: a connection from {peer} could not wake it: {err}"
            ));
            hang_up(conn).await;
            return;
        }
    };
    let Some(backend) = to.backend(&name, ep, targets.as_deref()) else {
        return;
    };
    if !pass.good() {
        return hang_up(conn).await;
    }
    let answered = targets
        .filter(|_| matches!(to, To::Listener(_)))
        .and_then(|t| t.answered(&name));
    let mut conn = conn;
    let over = tokio::select! {
        biased;
        () = pass.ended() => true,
        carried = splice(&shared.engine, &name, (&mut conn, answered), &backend, to.opens_within()) => !carried,
    };
    if over {
        hang_up(conn).await;
    }
}

/// How long, and for how much, a client is listened to after it is told there is nothing here.
const HANG_UP: std::time::Duration = std::time::Duration::from_secs(1);
const HANG_UP_BYTES: u64 = 256 << 10;

/// Ends a connection nothing serves with an end, not a reset: a socket closed with bytes unread is reset, which a
/// client reads as a server that broke. So the end is sent, and what the client had already said is read first.
async fn hang_up(mut conn: TcpStream) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let _ = conn.shutdown().await;
    let mut rest = conn.take(HANG_UP_BYTES);
    let _ = tokio::time::timeout(HANG_UP, tokio::io::copy(&mut rest, &mut tokio::io::sink())).await;
}

/// Connects to `backend`, again and again for as long as `within` while nothing listens there.
async fn reach(
    backend: &str,
    within: std::time::Duration,
) -> std::io::Result<doze_os::net::Stream> {
    let since = std::time::Instant::now();
    loop {
        let dialed = match backend.strip_prefix("unix:") {
            Some(p) => doze_os::net::connect_unix(p).await,
            None => doze_os::net::connect_tcp(backend).await,
        };
        if dialed.is_ok() || since.elapsed() >= within {
            return dialed;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Carries `conn` to `backend`, which may take `within` to open, until either ends; `false`: there was nobody. `answered` is
/// done at the first that comes back.
async fn splice(
    engine: &Engine,
    name: &str,
    (conn, answered): (&mut TcpStream, Option<Box<dyn FnOnce() + Send>>),
    backend: &str,
    within: std::time::Duration,
) -> bool {
    let dialed = reach(backend, within).await;
    let mut upstream = match dialed {
        Ok(b) => b,
        Err(err) => {
            crate::say::say(format_args!("front {name}: {backend}: {err}"));
            return false;
        }
    };
    // Counted against this declaration of it: a connection that outlives a remove and an add of the same name does
    // not count against the new one.
    let held = engine.hold(name);
    let _ = match answered {
        None => tokio::io::copy_bidirectional(conn, &mut upstream).await,
        Some(then) => {
            let mut upstream = Answers::new(upstream, then);
            tokio::io::copy_bidirectional(conn, &mut upstream).await
        }
    };
    drop(held);
    true
}

/// An address as the front dials it: a socket path with `unix:` before it, or `host:port`.
pub fn dial(a: &Address) -> String {
    match a {
        Address::Unix(p) => format!("unix:{p}"),
        Address::Tcp(t) => t.clone(),
    }
}

#[cfg(test)]
#[path = "front_tests.rs"]
mod tests;
