//! The front for UDP: what
//! [`crate::front`] does for a TCP connection, for datagrams. Each client address is a session with a connected
//! socket of its own to the instance's backend. A session's first datagram wakes the instance; what arrives while it
//! wakes is held (at most [`Limits::held_bytes`], for at most [`Limits::wake_within`]) and passed on in order once it
//! is awake. A session holds the instance awake while it lives and ends after [`Limits::idle`] with no datagram
//! either way. At most [`Limits::sessions`] live at once; past that the one that has gone longest without a datagram
//! from its client goes.
//!
//! The instance sees the relay's address, not the client's, as with every relay doze has. A datagram the relay
//! cannot pass on (held past its bounds, a backend that refuses) is dropped, as UDP allows.

use crate::door::{Door, Entered};
use crate::front::Shared;
use crate::gate::Pass;
use doze_module_host::BoxFuture;
use doze_module_proto::network::MAIN;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// The largest datagram over IPv4, and so each buffer's size.
const MAX_DATAGRAM: usize = 65_535;

/// The relay's bounds (dc decision 0019's, so a datagram meets the same ones by name and through the engine).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Datagrams queued for one session.
    pub(crate) held: usize,
    /// Bytes queued for one session.
    pub(crate) held_bytes: usize,
    /// How long a wake may take before what it held is dropped.
    pub(crate) wake_within: Duration,
    /// How long a session lives with no datagram either way.
    pub(crate) idle: Duration,
    /// Sessions at once, per listener.
    pub(crate) sessions: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            held: 64,
            held_bytes: 256 * 1024,
            wake_within: Duration::from_secs(30),
            idle: Duration::from_secs(60),
            sessions: 1024,
        }
    }
}

/// What a session asks of the daemon.
pub(crate) trait Backend: Send + Sync {
    /// Wakes the instance; where its listener is reached (`127.0.0.1:<port>`), or `None` when it cannot be.
    fn wake<'a>(&'a self, pass: &'a mut Pass) -> BoxFuture<'a, Option<String>>;
    /// Where a session is counted from its first datagram to its end, and none begins once it is shut.
    fn door(&self) -> &Door;
    /// Counts one more holder until the returned value is dropped.
    fn hold(&self) -> Box<dyn Send>;
    /// A session begins; `None`: nothing goes through now. It ends when what this answers says so.
    fn arrive(&self) -> Option<Pass> {
        Some(Pass::default())
    }
}

struct Session {
    tx: mpsc::Sender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
    /// When its client last sent: the one longest without goes first when the sessions are full.
    seen: Instant,
    id: u64,
}

type Sessions = Arc<Mutex<HashMap<SocketAddr, Session>>>;

/// Relays datagrams arriving at `socket` until the task is aborted.
pub(crate) async fn relay(socket: Arc<UdpSocket>, backend: Arc<dyn Backend>, limits: Limits) {
    let sessions: Sessions = Arc::default();
    let mut buf = vec![0u8; MAX_DATAGRAM];
    let mut next = 0u64;
    loop {
        let (n, peer) = match socket.recv_from(&mut buf).await {
            Ok(got) => got,
            // An ICMP error about an earlier answer (a client gone) surfaces here on some systems: not the socket's.
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            }
        };
        let Some(data) = buf.get(..n).map(<[u8]>::to_vec) else {
            continue;
        };
        let mut all = crate::lock(&sessions);
        if !all.contains_key(&peer) {
            let Some(inside) = backend.door().enter() else {
                continue;
            };
            if all.len() >= limits.sessions.max(1) {
                evict_one(&mut all);
            }
            next += 1;
            let (tx, rx) = mpsc::channel(limits.held.max(1));
            let queued = Arc::new(AtomicUsize::new(0));
            let s = Session {
                tx,
                queued: queued.clone(),
                seen: Instant::now(),
                id: next,
            };
            all.insert(peer, s);
            let run = Run {
                socket: socket.clone(),
                peer,
                backend: backend.clone(),
                sessions: sessions.clone(),
                queued,
                limits,
                id: next,
                _inside: inside,
            };
            doze_os::task::spawn(run.session(rx));
        }
        if let Some(s) = all.get_mut(&peer) {
            s.seen = Instant::now();
            offer(s, data, limits.held_bytes);
        }
    }
}

/// Queues a datagram for its session, unless that would pass the session's bounds.
fn offer(s: &Session, data: Vec<u8>, held_bytes: usize) {
    let n = data.len();
    if s.queued.load(Ordering::Relaxed).saturating_add(n) > held_bytes {
        return;
    }
    s.queued.fetch_add(n, Ordering::Relaxed);
    if s.tx.try_send(data).is_err() {
        s.queued.fetch_sub(n, Ordering::Relaxed);
    }
}

/// Ends the session that has gone longest without a datagram from its client (its task sees its queue closed).
fn evict_one(all: &mut HashMap<SocketAddr, Session>) {
    if let Some(peer) = all.iter().min_by_key(|(_, s)| s.seen).map(|(p, _)| *p) {
        all.remove(&peer);
    }
}

struct Run {
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    backend: Arc<dyn Backend>,
    sessions: Sessions,
    queued: Arc<AtomicUsize>,
    limits: Limits,
    id: u64,
    _inside: Entered,
}

impl Run {
    async fn session(self, mut rx: mpsc::Receiver<Vec<u8>>) {
        if let Some(mut pass) = self.backend.arrive()
            && let Some(up) = self.dial(&mut pass).await
            && pass.good()
        {
            let _held = self.backend.hold();
            tokio::select! {
                biased;
                () = pass.ended() => {}
                () = self.pass(&up, &mut rx) => {}
            }
        }
        let mut all = crate::lock(&self.sessions);
        if all.get(&self.peer).is_some_and(|s| s.id == self.id) {
            all.remove(&self.peer);
        }
    }

    /// Wakes the instance (within the bound) and connects a socket of the session's own to it.
    async fn dial(&self, pass: &mut Pass) -> Option<UdpSocket> {
        let to = tokio::time::timeout(self.limits.wake_within, self.backend.wake(pass))
            .await
            .ok()
            .flatten()?;
        let to: SocketAddr = to.parse().ok()?;
        let any: SocketAddr = if to.is_ipv4() {
            ([127, 0, 0, 1], 0).into()
        } else {
            (std::net::Ipv6Addr::LOCALHOST, 0).into()
        };
        let up = UdpSocket::bind(any).await.ok()?;
        up.connect(to).await.ok()?;
        Some(up)
    }

    /// Passes datagrams both ways until the session is idle or its queue is closed.
    async fn pass(&self, up: &UdpSocket, rx: &mut mpsc::Receiver<Vec<u8>>) {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        loop {
            let step = tokio::time::timeout(self.limits.idle, async {
                tokio::select! {
                    d = rx.recv() => match d {
                        Some(d) => {
                            self.queued.fetch_sub(d.len(), Ordering::Relaxed);
                            let _ = up.send(&d).await;
                            true
                        }
                        None => false,
                    },
                    r = up.recv(&mut buf) => {
                        // A refusal from the backend (it closed its port) is not the session's end.
                        if let Ok(n) = r && let Some(d) = buf.get(..n) {
                            let _ = self.socket.send_to(d, self.peer).await;
                        }
                        true
                    }
                }
            });
            if !matches!(step.await, Ok(true)) {
                return;
            }
        }
    }
}

/// A stack instance's listener as a relay's backend: woken through the engine, as a TCP connection wakes it.
struct Woken {
    shared: Arc<Shared>,
    name: String,
    listener: String,
}

impl Backend for Woken {
    fn wake<'a>(&'a self, pass: &'a mut Pass) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let ep = match self.shared.wake(&self.name, pass).await {
                Ok(ep) => ep,
                Err(err) => {
                    crate::say::say(format_args!(
                        "front {}: a datagram could not wake it: {err}",
                        self.name
                    ));
                    return None;
                }
            };
            let to = if self.listener == MAIN {
                Some(ep.backend)
            } else {
                let targets = self.shared.targets.get()?;
                targets.listener(&self.name, &self.listener)
            };
            // A socket file carries no datagrams: a UDP listener's backend is a loopback port.
            to.filter(|b| !b.starts_with("unix:"))
        })
    }

    fn door(&self) -> &Door {
        &self.shared.door
    }

    fn hold(&self) -> Box<dyn Send> {
        Box::new(self.shared.engine.hold(&self.name))
    }

    fn arrive(&self) -> Option<Pass> {
        self.shared.gates.arrive(&self.name)
    }
}

/// Serves `socket` (a duplicate of it: the original stays with its lease and forwarding) for `name`'s `listener`.
pub(crate) fn serve(
    shared: &Arc<Shared>,
    name: &str,
    listener: &str,
    socket: &std::net::UdpSocket,
) -> std::io::Result<JoinHandle<()>> {
    let s = socket.try_clone()?;
    s.set_nonblocking(true)?;
    let s = Arc::new(UdpSocket::from_std(s)?);
    let front = shared.clone();
    let backend = Arc::new(Woken {
        shared: shared.clone(),
        name: name.to_owned(),
        listener: listener.to_owned(),
    });
    Ok(doze_os::task::spawn(async move {
        front.taking().await;
        relay(s, backend, Limits::default()).await;
    }))
}

#[cfg(test)]
#[path = "front_udp_tests.rs"]
mod tests;
