//! The half that touches the machine: claim, listen, route, and the grant.

use crate::plan::{Addressing, InstancePlan, ListenerPlan, Plan};
use doze_module_proto::msg::instance::{Address, Granted};
use doze_names::{Forwarding, Lease, Name, Registry, Tier};
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::net::{SocketAddrV4, TcpListener, UdpSocket};

/// What went wrong binding one instance, and which.
#[derive(Debug)]
pub struct Error {
    pub instance: String,
    pub source: doze_names::Error,
    /// The address it was listening on when that failed (`127.0.0.1:5432`, `db.shop.doze:5432`).
    pub at: Option<Box<str>>,
}

/// A failure inside one instance's binding, before it is said whose.
struct Failed {
    source: doze_names::Error,
    at: Option<Box<str>>,
}

impl From<doze_names::Error> for Failed {
    fn from(source: doze_names::Error) -> Failed {
        Failed { source, at: None }
    }
}

impl From<std::io::Error> for Failed {
    fn from(e: std::io::Error) -> Failed {
        Failed::from(doze_names::Error::from(e))
    }
}

/// `r` with the address it was listening on, for the message.
fn listening<T>(r: Result<T, impl Into<doze_names::Error>>, at: String) -> Result<T, Failed> {
    r.map_err(|e| Failed {
        source: e.into(),
        at: Some(at.into()),
    })
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.source {
            doze_names::Error::Held { host, pid, owner } => write!(
                f,
                "{}: {host} is already in use on this machine by {owner} (pid {pid}): stop it, or rename this stack \
                 or service",
                self.instance
            ),
            doze_names::Error::Io(io) if self.at.is_some() => write!(
                f,
                "{} cannot listen on {}: {io}",
                self.instance,
                self.at.as_deref().unwrap_or_default()
            ),
            e => write!(f, "{}: {e}", self.instance),
        }
    }
}

impl std::error::Error for Error {}

/// One listener, bound: the sockets the core's front serves, and what the module is told.
#[derive(Debug)]
pub struct BoundListener {
    /// Where TCP is accepted; `None` for a UDP-only listener.
    pub socket: Option<TcpListener>,
    /// Where UDP arrives, for a listener that carries it (doze.hcl `protocol = "udp"` or `"both"`).
    pub udp: Option<UdpSocket>,
    /// The same port of `::1`, for one that is on 127.0.0.1 ([`crate::localhost`]): TCP, and UDP.
    pub beside: (Option<TcpListener>, Option<UdpSocket>),
    /// Where clients reach it: the name's address and the public port (the socket itself may be a private port of
    /// the network daemon's interface, where addresses are translated, or one behind the front door's port).
    pub public: std::net::SocketAddr,
    /// Where the front door sends what comes for its names (`doze_names::Lease::route`).
    pub target: String,
    pub granted: Granted,
    _forwarding: Vec<Forwarding>,
}

/// One instance, bound.
#[derive(Debug)]
pub struct BoundInstance {
    /// Empty when names are off.
    pub host: String,
    pub listeners: BTreeMap<String, BoundListener>,
    /// The claim on its name (none when names are off): what more names for the same listeners (an app's own
    /// domains) are twinned onto. Released with the [`Bound`] it is in.
    pub lease: Option<Lease>,
    /// Route names another program holds, said as `"<host> is held by <owner> (pid <n>)"`: the instance runs without
    /// them (its own name held is an error instead).
    pub held: Vec<String>,
    /// Listeners whose port something else had. With no name, a web page beside the main listener (a console), said as
    /// "`<listener>`: `<addr>` is taken; it is at `<addr>` instead". Else routed ones, said as "… it is reached by its
    /// name only": on a shared address (no machine setup) a console's conventional port is often another program's,
    /// and the front door reaches the listener by name wherever it listens.
    pub moved: Vec<String>,
}

impl BoundInstance {
    /// The grant, as protocol 2's `Instance::listeners` carries it.
    pub fn grants(&self) -> BTreeMap<String, Granted> {
        self.listeners
            .iter()
            .map(|(k, l)| (k.clone(), l.granted.clone()))
            .keyed()
    }
}

/// A stack, bound. Dropping it closes every port and releases every name (twins first).
#[derive(Debug)]
pub struct Bound {
    pub instances: BTreeMap<String, BoundInstance>,
    leases: Vec<Lease>,
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.instances.clear();
        for lease in self.leases.iter().rev() {
            let _ = lease.release();
        }
    }
}

/// Carries out `plan` against `reg`. `backend` says where the engine itself listens for each listener (a socket in
/// the instance's directory, or a loopback port): the proxy's other end, which this crate does not choose.
pub fn bind(
    plan: &Plan,
    reg: &Registry,
    backend: &dyn Fn(&str, &ListenerPlan) -> Address,
) -> Result<Bound, Error> {
    let mut bound = Bound {
        instances: BTreeMap::new(),
        leases: Vec::new(),
    };
    for i in &plan.instances {
        let fail = |f: Failed| Error {
            instance: i.name.clone(),
            source: f.source,
            at: f.at,
        };
        let inst = match (&i.host, plan.addressing) {
            (Some(host), Addressing::Own) => {
                bind_named(i, host, reg, None, backend, &mut bound.leases).map_err(fail)?
            }
            (Some(host), Addressing::Shared) => {
                let at = Some(crate::LOOPBACK);
                bind_named(i, host, reg, at, backend, &mut bound.leases).map_err(fail)?
            }
            _ => bind_loopback(i, backend).map_err(fail)?,
        };
        bound.instances.insert(i.name.clone(), inst);
    }
    Ok(bound)
}

fn granted(i: &InstancePlan, l: &ListenerPlan, backend: Address) -> Granted {
    i.granted(l, backend)
}

fn bind_loopback(
    i: &InstancePlan,
    backend: &dyn Fn(&str, &ListenerPlan) -> Address,
) -> Result<BoundInstance, Failed> {
    let mut listeners = BTreeMap::new();
    let mut moved = Vec::new();
    // Without a name nothing leads to a page, and its port is the program's.
    for l in i.listeners.iter().filter(|l| l.page.is_none()) {
        let at = SocketAddrV4::new(crate::LOOPBACK, l.port);
        let (socket, six) = match l.transport.tcp() {
            true => open_loopback(l, at, &mut moved).map(|(s, six)| (Some(s), six))?,
            false => (None, None),
        };
        // UDP on the port TCP got (the same number, when the plan said 0), or the planned one.
        let udp_at = match &socket {
            Some(t) => SocketAddrV4::new(crate::LOOPBACK, t.local_addr()?.port()),
            None => at,
        };
        let udp = match l.transport.udp() {
            true => Some(listening(UdpSocket::bind(udp_at), at.to_string())?),
            false => None,
        };
        let public = match (&socket, &udp) {
            (Some(t), _) => t.local_addr()?,
            (None, Some(u)) => u.local_addr()?,
            (None, None) => std::net::SocketAddr::V4(at),
        };
        let six_udp = match &udp {
            Some(_) => beside_udp(public.port())?,
            None => None,
        };
        let own = ListenerPlan {
            port: if l.port == 0 { 0 } else { public.port() },
            ..l.clone()
        };
        let granted = granted(i, &own, backend(&i.name, l));
        let bl = BoundListener {
            target: public.to_string(),
            public,
            socket,
            udp,
            beside: (six, six_udp),
            granted,
            _forwarding: Vec::new(),
        };
        listeners.insert(l.name.clone(), bl);
    }
    let host = String::new();
    Ok(BoundInstance {
        host,
        listeners,
        lease: None,
        held: Vec::new(),
        moved,
    })
}

fn beside_udp(port: u16) -> Result<Option<UdpSocket>, Failed> {
    listening(
        crate::localhost::udp(port),
        crate::localhost::beside(port).to_string(),
    )
}

/// Listens for `l` at `at` and beside it, or on a port of the system's when that one is taken and `l` may move.
fn open_loopback(
    l: &ListenerPlan,
    at: SocketAddrV4,
    moved: &mut Vec<String>,
) -> Result<(TcpListener, Option<TcpListener>), Failed> {
    let failed =
        |(e, at): crate::localhost::Taken| listening(Err::<_, std::io::Error>(e), at.to_string());
    match crate::localhost::both(at) {
        Err((e, taken)) if e.kind() == std::io::ErrorKind::AddrInUse && l.moves(false) => {
            let any = SocketAddrV4::new(crate::LOOPBACK, 0);
            let opened = crate::localhost::both(any).or_else(failed)?;
            let now = opened.0.local_addr()?;
            moved.push(format!(
                "{}: {taken} is taken; it is at {now} instead",
                l.name
            ));
            Ok(opened)
        }
        r => r.or_else(failed),
    }
}

/// Claims `host` (at `at`, or at an address of its own) and listens on it.
fn bind_named(
    i: &InstancePlan,
    host: &str,
    reg: &Registry,
    at: Option<std::net::Ipv4Addr>,
    backend: &dyn Fn(&str, &ListenerPlan) -> Address,
    leases: &mut Vec<Lease>,
) -> Result<BoundInstance, Failed> {
    let qualified = |host: &str| Name {
        host: host.to_string(),
        tier: Tier::Qualified,
    };
    let lease = match at {
        Some(ip) => reg.claim_at(&qualified(host), ip)?,
        None => reg.claim(&qualified(host))?,
    };
    leases.push(lease.clone());
    let mut listeners = BTreeMap::new();
    let mut held = Vec::new();
    let mut moved = Vec::new();
    for l in &i.listeners {
        if !l.transport.tcp() {
            listeners.insert(l.name.clone(), bind_udp(i, l, &lease, backend)?);
            continue;
        }
        let (opened, six, public) = open(i, l, reg, &lease, at.is_some(), &mut moved)?;
        let target = target(l, opened.addr());
        let (socket, forwarding) = opened.into_parts();
        route(&lease, l, &target, leases, &mut held)?;
        let mut bl = BoundListener {
            socket: Some(socket),
            udp: None,
            beside: (six, None),
            public,
            target,
            granted: granted(i, l, backend(&i.name, l)),
            _forwarding: forwarding.into_iter().collect(),
        };
        if l.transport.udp() {
            let (u, f) = lease_udp(&lease, public.port(), i, l)?;
            if on_loopback(public) {
                bl.beside.1 = beside_udp(public.port())?;
            }
            bl.udp = Some(u);
            bl._forwarding.extend(f);
        }
        listeners.insert(l.name.clone(), bl);
    }
    let host = host.to_string();
    Ok(BoundInstance {
        host,
        listeners,
        lease: Some(lease),
        held,
        moved,
    })
}

fn on_loopback(at: std::net::SocketAddr) -> bool {
    at.ip() == std::net::IpAddr::from(crate::LOOPBACK)
}

/// What listens for a name, beside it when it is on 127.0.0.1, and where clients reach it.
type Opened = (
    doze_names::listen::Listener,
    Option<TcpListener>,
    std::net::SocketAddr,
);

/// Listens for `l` on its name, and says where clients reach it. `shared`: the address is not its own.
fn open(
    i: &InstancePlan,
    l: &ListenerPlan,
    reg: &Registry,
    lease: &Lease,
    shared: bool,
    moved: &mut Vec<String>,
) -> Result<Opened, Failed> {
    // A page's port is the program's own, which may listen there at every address: doze listens anywhere else. Where
    // addresses are translated nothing of the name's can be in its way.
    if l.page.is_some() && !lease.translated() {
        let opened = listening(lease.listen_any(), i.addr(l))?;
        let public = opened.addr();
        return Ok((opened, None, public));
    }
    // On the front door's port the name is answered by the front door, at every address that can be bound: it listens
    // behind it, and a client that connects to the name's own port is brought here by the route.
    if !l.routes.is_empty() && !lease.translated() && reg.front_door_takes(l.port) {
        let opened = listening(lease.listen_any(), i.addr(l))?;
        return Ok((opened, None, SocketAddrV4::new(lease.ip, l.port).into()));
    }
    let both = lease.listen(l.port).and_then(|opened| {
        let here = on_loopback(opened.addr());
        // Taken there is taken: `localhost` would lead to who has it.
        let six = here.then(|| crate::localhost::tcp(l.port)).transpose()?;
        Ok((opened, six.flatten()))
    });
    let (opened, six) = match both {
        // Shared address, a routed listener, its port taken: listen anywhere, the route still finds it.
        Err(doze_names::Error::Io(e))
            if shared && !l.routes.is_empty() && e.kind() == std::io::ErrorKind::AddrInUse =>
        {
            moved.push(format!(
                "{}: {} is taken; it is reached by its name only",
                l.name,
                i.addr(l)
            ));
            (listening(lease.listen_any(), i.addr(l))?, None)
        }
        r => listening(r, i.addr(l))?,
    };
    let public = opened.addr();
    Ok((opened, six, public))
}

/// Where the front door dials `l`, which listens at `at`: the name's address and public port, as every client does (Go's
/// route was the public address too). Where addresses are translated the socket is on the network daemon's own address,
/// which this machine routes into the daemon's tunnel, and the daemon only turns a name's address into a private port: a
/// dial to the socket itself is dropped, and a request through the front door hangs. What serves 443 speaks TLS, and a
/// page that says so.
fn target(l: &ListenerPlan, at: std::net::SocketAddr) -> String {
    let tls = l.page.as_ref().map_or(l.port == 443, |p| p.tls);
    match tls {
        true => format!("{}{at}", doze_names::front::TLS_UNCHECKED),
        false => at.to_string(),
    }
}

/// A listener's routes to `target`: on the name itself, or on a twin name claimed beside it (one held elsewhere is
/// noted in `held`, not failed).
fn route(
    lease: &Lease,
    l: &ListenerPlan,
    target: &str,
    leases: &mut Vec<Lease>,
    held: &mut Vec<String>,
) -> Result<(), Failed> {
    for r in &l.routes {
        if !r.twin {
            lease.route(target)?;
            continue;
        }
        let twin = Name {
            host: r.host.clone(),
            tier: Tier::Qualified,
        };
        match lease.twin(&twin) {
            Ok(twin) => {
                twin.route(target)?;
                leases.push(twin);
            }
            Err(doze_names::Error::Held { host, pid, owner }) => {
                held.push(format!("{host} is held by {owner} (pid {pid})"));
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// A UDP-only listener on a name: its socket, and what the module is told.
fn bind_udp(
    i: &InstancePlan,
    l: &ListenerPlan,
    lease: &Lease,
    backend: &dyn Fn(&str, &ListenerPlan) -> Address,
) -> Result<BoundListener, Failed> {
    let (udp, forwarding) = lease_udp(lease, l.port, i, l)?;
    let six = match on_loopback(SocketAddrV4::new(lease.ip, l.port).into()) {
        true => beside_udp(l.port)?,
        false => None,
    };
    let bl = BoundListener {
        socket: None,
        beside: (None, six),
        public: std::net::SocketAddr::V4(SocketAddrV4::new(lease.ip, l.port)),
        target: String::new(),
        udp: Some(udp),
        granted: granted(i, l, backend(&i.name, l)),
        _forwarding: forwarding.into_iter().collect(),
    };
    Ok(bl)
}

/// A UDP socket on `lease`'s `port`, and its registration where the address is translated.
fn lease_udp(
    lease: &Lease,
    port: u16,
    i: &InstancePlan,
    l: &ListenerPlan,
) -> Result<(UdpSocket, Option<Forwarding>), Failed> {
    let opened = listening(lease.listen_udp(port), format!("{}/udp", i.addr(l)))?;
    Ok(opened.into_parts())
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "udp_tests.rs"]
mod udp_tests;
