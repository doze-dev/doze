//! The resolver: a small DNS server answering the zone from the shared registry, and the take-over loop that makes
//! the zone survive any one program. With doze, doze-aws and doze-kafka as peers, the one holding the socket may exit
//! while others still run, so every peer keeps trying; whoever holds it answers for all of them.

use crate::Registry;
use crate::front::RESOLVER_KEY;
use crate::prefer::{Netd, Prefer};
use crate::standby::Standby;
use crate::upstream::Upstreams;
use crate::wire::{RELAY_TTL, answer, cap_ttl};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// How often a peer that lost the bind tries again where nothing tells it the holder let go ([`crate::standby`]).
#[cfg(test)]
pub(crate) const RETRY: Duration = crate::standby::RETRY;

/// What the server asks for each question.
pub type Resolve = Arc<dyn Fn(&str) -> Option<Ipv4Addr> + Send + Sync>;
/// Where the server says what it is doing ("standing by", "serving").
pub type Log = Arc<dyn Fn(String) + Send + Sync>;

/// How to serve.
#[derive(Clone)]
#[allow(missing_debug_implementations, reason = "it holds closures")]
pub struct ResolverConfig {
    pub addr: String,
    pub resolve: Resolve,
    /// The registry to record this process in while it holds the socket (so peers can say who serves, rather than
    /// blaming a stranger on the port).
    pub registry: Option<Registry>,
    pub upstreams: Arc<Upstreams>,
    pub log: Log,
    /// The network daemon this program leaves the socket to ([`crate::prefer`]): asked before each bind, and while
    /// serving at each change to the registry's folder and on a slow timer. `None` (the daemon's own): never.
    pub prefer: Option<Arc<Prefer>>,
}

impl ResolverConfig {
    /// Answers the zone from `reg`, at the zone's address ([`crate::resolver_addr`]), forwarding to the machine's
    /// upstreams.
    pub fn from_registry(reg: &Registry) -> ResolverConfig {
        let r = reg.clone();
        ResolverConfig {
            addr: crate::resolver_addr(),
            resolve: Arc::new(move |host| {
                let e = r.resolve_entry(host)?;
                if !e.wake.is_empty() && !e.is_parked() {
                    crate::prewake::poke(&e.wake);
                }
                e.addr()
            }),
            registry: Some(reg.clone()),
            upstreams: Arc::new(Upstreams::system()),
            log: Arc::new(|_| {}),
            prefer: None,
        }
    }
}

/// The zone's DNS server for as long as this process holds the socket. Whether or not it ever wins the bind is
/// invisible to callers: the names resolve either way, because whoever holds it reads the same registry.
#[derive(Debug)]
pub struct Resolver {
    stop: watch::Sender<bool>,
    bound: watch::Receiver<bool>,
    task: JoinHandle<()>,
}

/// Starts serving (inside a tokio runtime). Never fails: standing by is the normal case for all peers but one.
pub fn serve(cfg: ResolverConfig) -> Resolver {
    let (stop, stop_rx) = watch::channel(false);
    let (bound_tx, bound) = watch::channel(false);
    let task = doze_os::task::spawn(run(cfg, stop_rx, bound_tx));
    Resolver { stop, bound, task }
}

impl Resolver {
    /// Whether this process holds the socket within `within` (tests; production does not care which peer serves).
    pub async fn bound(&mut self, within: Duration) -> bool {
        tokio::time::timeout(within, self.bound.wait_for(|b| *b))
            .await
            .is_ok_and(|r| r.is_ok())
    }

    /// Whether this process holds the socket now.
    pub fn holding(&self) -> bool {
        *self.bound.borrow()
    }

    /// Ends like a `kill -9`: the socket closes with the task, and nothing is written (the holder record stays).
    ///
    /// Returns once the task has ended, as a killed process's sockets are closed by the time it is seen gone. An
    /// abort alone only asks: the task drops its socket when a worker next polls it, and a resolver started at once
    /// on the same address found it still bound and, on Linux, waited `standby::RETRY` (2 s), the whole of the
    /// prefer table's window (3 to 4 in 30 runs in a Linux VM, the holder's task ending a millisecond after the new
    /// bind failed).
    #[cfg(all(test, unix))]
    pub(crate) async fn kill(self) {
        self.task.abort();
        let _ = self.task.await;
    }

    /// Stops serving and releases the socket, letting a peer take over.
    pub async fn close(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }
}

/// After a handback, how long a running network daemon is given to take the socket before a program that can bind it
/// again decides the daemon is not answering: its next try at the latest (`standby::RETRY` where nothing is watched).
const GRACE: Duration = Duration::from_secs(3);

async fn run(cfg: ResolverConfig, mut stop: watch::Receiver<bool>, bound: watch::Sender<bool>) {
    let mut announced = false;
    let mut standby = Standby::new(cfg.registry.as_ref().map(Registry::path));
    let mut yielded = false;
    let mut grace: Option<tokio::time::Instant> = None;
    loop {
        let netd = netd_now(&cfg, grace).await;
        if netd == Netd::Starting {
            stand_back(&cfg, &mut yielded, &mut announced, &mut standby);
            if standby.wait(&mut stop).await {
                return;
            }
            continue;
        }
        match UdpSocket::bind(&cfg.addr).await {
            Ok(sock) => {
                yielded = false;
                standby.held();
                if netd == Netd::Up {
                    not_answering(&cfg);
                }
                // Recorded before Bound is released: whoever waited may ask the registry who has it at once.
                if let Some(r) = &cfg.registry {
                    let _ = r.claim_holder(RESOLVER_KEY, &cfg.addr);
                }
                let _ = bound.send(true);
                (cfg.log)(format!("names: serving {} on {}", crate::SUFFIX, cfg.addr));
                announced = false;
                let sock = Arc::new(sock);
                let handed =
                    answer_until_stopped(Arc::clone(&sock), &cfg, &mut stop, &mut standby).await;
                // The record goes while the socket is still held (once it closes a peer may bind and record itself),
                // and only if it is still this resolver's own: peers in one process share a pid, so a release by pid
                // alone erased the successor's record when the two crossed (windows-11-arm, before 243d848e).
                if let Some(r) = &cfg.registry {
                    let _ = r.release_holder(RESOLVER_KEY, &cfg.addr);
                }
                let _ = bound.send(false);
                drop(sock);
                if *stop.borrow() {
                    return;
                }
                if handed {
                    (cfg.log)(format!(
                        "names: handing {} back to {}",
                        crate::SUFFIX,
                        crate::prefer::NETD_OWNER
                    ));
                    grace = Some(tokio::time::Instant::now() + GRACE);
                    continue;
                }
            }
            // The daemon has it, as it should.
            Err(e) if netd == Netd::Up && e.kind() == std::io::ErrorKind::AddrInUse => {
                stand_back(&cfg, &mut yielded, &mut announced, &mut standby);
            }
            // Nothing says who holds it: likely a socket let go a moment ago (a peer's, or this program's own), so
            // try again soon before naming a stranger.
            Err(e) if !announced && unclaimed(&cfg, &e) && standby.doubt() => {}
            Err(e) if !announced => {
                (yielded, announced) = (false, true);
                (cfg.log)(why_not(&cfg, &e));
            }
            Err(_) => {}
        }
        if standby.wait(&mut stop).await {
            return;
        }
    }
}

/// What the network daemon is now; within [`GRACE`] of a handback, a running one is still starting.
async fn netd_now(cfg: &ResolverConfig, grace: Option<tokio::time::Instant>) -> Netd {
    let netd = match &cfg.prefer {
        Some(p) => p.check().await,
        None => Netd::Absent,
    };
    if netd == Netd::Up && grace.is_some_and(|g| tokio::time::Instant::now() < g) {
        return Netd::Starting;
    }
    netd
}

/// This program bound the socket while the network daemon ran: the daemon is not answering.
fn not_answering(cfg: &ResolverConfig) {
    if let Some(p) = &cfg.prefer {
        p.not_serving();
        (cfg.log)(format!(
            "names: {} (pid {}) runs but does not answer {}; serving it",
            crate::prefer::NETD_OWNER,
            p.pid().unwrap_or_default(),
            crate::SUFFIX
        ));
    }
}

/// Leaves the socket to the network daemon: said once, and no quick retries after a change.
fn stand_back(
    cfg: &ResolverConfig,
    yielded: &mut bool,
    announced: &mut bool,
    standby: &mut Standby,
) {
    if !*yielded {
        (cfg.log)(format!(
            "names: {} serves {}; standing by",
            crate::prefer::NETD_OWNER,
            crate::SUFFIX
        ));
    }
    (*yielded, *announced) = (true, false);
    standby.calm();
}

/// Returns when the network daemon is back to take the socket: asked at each change to the registry's folder (its file
/// is written there as it starts) and on [`crate::standby::YIELDED`]'s timer. Never, without one; never for a daemon
/// found not answering ([`Prefer::not_serving`]).
pub(crate) async fn handback(prefer: Option<&Prefer>, standby: &mut Standby) {
    let Some(p) = prefer else {
        return std::future::pending().await;
    };
    loop {
        standby.nudge().await;
        if p.check().await != Netd::Absent {
            return;
        }
    }
}

/// The bind failed for want of the address and no doze peer is recorded holding it.
fn unclaimed(cfg: &ResolverConfig, e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::AddrInUse
        && cfg
            .registry
            .as_ref()
            .and_then(Registry::resolver_holder)
            .is_none()
}

/// Why this process is not serving, naming who is when the registry knows.
fn why_not(cfg: &ResolverConfig, e: &std::io::Error) -> String {
    let z = crate::SUFFIX;
    if e.kind() != std::io::ErrorKind::AddrInUse {
        return format!("names: cannot serve {z} ({e}); names will not resolve");
    }
    match cfg.registry.as_ref().and_then(Registry::resolver_holder) {
        Some(h) => format!(
            "names: {} is serving {z} (pid {}); standing by",
            h.owner, h.pid
        ),
        // Not a doze peer: on Linux usually systemd-resolved or dnsmasq on the wildcard.
        None => format!(
            "names: something other than doze holds {}, so {z} names will not resolve through it; apex names \
             still work through the hosts file",
            cfg.addr
        ),
    }
}

/// Answers until stopped (`false`) or until the network daemon is back to take the socket (`true`).
async fn answer_until_stopped(
    sock: Arc<UdpSocket>,
    cfg: &ResolverConfig,
    stop: &mut watch::Receiver<bool>,
    standby: &mut Standby,
) -> bool {
    let mut buf = vec![0u8; 512];
    // Questions being forwarded hold the socket to send their answer: ended with this loop (the set aborts them when
    // dropped), so a socket handed back closes now and not when the slowest upstream gives up (4 s), long after the
    // network daemon stopped retrying.
    let mut forwards = tokio::task::JoinSet::new();
    // Kept across packets, so a steady stream of questions does not keep resetting its timer.
    let back = handback(cfg.prefer.as_deref(), standby);
    tokio::pin!(back);
    loop {
        while forwards.try_join_next().is_some() {}
        let (n, peer) = tokio::select! {
            _ = stop.changed() => return false,
            () = &mut back => return true,
            r = sock.recv_from(&mut buf) => match r { Ok(v) => v, Err(_) => return false },
        };
        let Some(q) = buf.get(..n).map(<[u8]>::to_vec) else {
            continue;
        };
        let Some((resp, forward)) = answer(&q, &*cfg.resolve) else {
            continue;
        };
        // Forwarding is for this machine, not for whoever can reach the socket: anyone else gets the NXDOMAIN.
        if !(forward && asked_from_here(peer.ip())) {
            let _ = sock.send_to(&resp, peer).await;
            continue;
        }
        let (sock, upstreams) = (sock.clone(), cfg.upstreams.clone());
        forwards.spawn(doze_os::task::boxed(async move {
            let reply = upstreams.forward(&q).await.map(|r| cap_ttl(&r, RELAY_TTL));
            let _ = sock.send_to(reply.as_deref().unwrap_or(&resp), peer).await;
        }));
    }
}

/// Whether a query came from this machine: loopback, the resolver's own address (Linux answers for its interface),
/// or a translated zone address (macOS).
fn asked_from_here(ip: IpAddr) -> bool {
    crate::on_this_machine(ip) || ip.to_string() == crate::RESOLVER_IP
}

/// A peer's address for tests: a free loopback UDP port nothing uses.
///
/// Picked below every system's ephemeral range (Linux starts at 32768, macOS and Windows at 49152). A port the OS
/// handed out and this function released is the next one it hands to someone else's `bind(":0")`: a test asking the
/// resolver from an ephemeral client socket could take the very port the resolver was about to bind, and the
/// take-over test failed that way under a parallel run.
///
/// The port is found with a socket bound and closed here, so no process this one starts may be started while that
/// socket is open: see [`apart_from_free_ports`].
pub fn free_udp_addr() -> std::io::Result<SocketAddr> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let seed = std::process::id().wrapping_mul(7919);
    let _apart = FINDING_PORTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for _ in 0..512 {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let port =
            20000 + u16::try_from(seed.wrapping_add(n.wrapping_mul(97)) % 12000).unwrap_or(0);
        if let Ok(s) = std::net::UdpSocket::bind(("127.0.0.1", port)) {
            return s.local_addr();
        }
    }
    std::net::UdpSocket::bind("127.0.0.1:0")?.local_addr()
}

/// Held while [`free_udp_addr`] has a socket open.
static FINDING_PORTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Runs `start` (a test starting a process) while no [`free_udp_addr`] has a socket open.
///
/// macOS has no `SOCK_CLOEXEC`: Rust makes a socket and marks it close-on-exec in a second call, so a process started
/// from another thread between the two keeps the socket, still bound after this process closes its copy. A `sleep`
/// a test started (or the `ps` that reads its start) took the port that way, and the resolver meant to bind it found
/// it held by something other than doze and stood by for `standby::STANDBY` (10 s): the prefer table's "not settled
/// within 2s (netd false, daemon false)" on macOS CI (run 48391365941). On a loaded Mac 11 of 15 runs of the table
/// failed so, and 1 of 75 once the tests started their processes through here (the product's own `ps`, in
/// `Prefer::check`, is not). Linux makes the socket close-on-exec in one call, and Windows makes it not inheritable.
pub fn apart_from_free_ports<T>(start: impl FnOnce() -> T) -> T {
    let _apart = FINDING_PORTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    start()
}

#[cfg(test)]
#[path = "resolver_tests.rs"]
pub(crate) mod tests;
