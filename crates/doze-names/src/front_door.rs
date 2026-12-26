//! The shared front door: one wildcard listener on :80 and one on :443 for every doze program, routing by Host and
//! SNI. A name should mean one URL (`http://aws.doze`, not `:4566` in one mode and port-less in another), and macOS
//! binds a privileged port only on the wildcard, so the port is shared the way the resolver is: first-come, take-over
//! when the holder exits, and the holder serving every peer's routes from the one registry, so a process that dies
//! stops being proxied to the moment it stops answering DNS.

use crate::certs::{CA_CHECK_EVERY, CaSource, Certs, Chosen, Refused};
use crate::door_conns::{DoorConns, Opened};
use crate::front::{
    INGRESS_KEY, INGRESS_NETD_KEY, INGRESS_NETD_TLS_KEY, INGRESS_TLS_KEY, ingress_bind,
    ingress_tls_bind,
};
use crate::resolver::Log;
use crate::room::{Room, Waits, places};
use crate::standby::Standby;
use crate::{Registry, SUFFIX};
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, watch};
use tokio::task::JoinHandle;
use tokio_rustls::LazyConfigAcceptor;

/// The https side: the settings every handshake shares, and where its certificate comes from. The certificate is
/// chosen after the client's hello is read, on a blocking thread (it may read files or mint a leaf), and handed to
/// that one handshake, so a slow mint holds up neither the async workers nor other names.
#[derive(Debug, Clone)]
struct Tls {
    base: Arc<rustls::ServerConfig>,
    certs: Arc<Certs>,
    /// The names a refusal was logged for: each said once (bounded), not at every retry of a client.
    said: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

/// How many refused names are remembered as said before the memory starts again.
const SAID_CAP: usize = 256;

impl Tls {
    /// Whether a refusal for `name` is new, and so worth a line in the log.
    fn first_refusal(&self, name: &str) -> bool {
        let Ok(mut said) = self.said.lock() else {
            return false;
        };
        if said.len() >= SAID_CAP {
            said.clear();
        }
        said.insert(name.to_owned())
    }
}

/// The log line for a refused https handshake: which name, and why.
pub(crate) fn refusal_line(name: &str, why: &Refused) -> String {
    format!("names: https://{name} refused: {why}")
}

/// Where to serve, and from what.
#[derive(Clone)]
#[allow(missing_debug_implementations, reason = "it holds a closure")]
pub struct FrontConfig {
    pub registry: Registry,
    pub plain: String,
    pub tls: String,
    /// The registry's keys this front door's holder is recorded under: http's and https's.
    keys: (&'static str, &'static str),
    /// The certificate authority's folder (it may not exist yet: it is followed as it appears).
    pub ca_dir: std::path::PathBuf,
    pub ca_check_every: Duration,
    pub log: Log,
    /// How many connections it holds at once.
    pub(crate) places: usize,
    pub(crate) waits: Waits,
    /// Where the network daemon's own front door records its open connections, for the packets of each.
    pub(crate) conns: Option<Arc<DoorConns>>,
}

impl FrontConfig {
    /// The zone's front door: :80 and :443 (or as moved by the environment), the authority under the doze home.
    pub fn for_zone(reg: &Registry, ca_dir: &Path) -> FrontConfig {
        FrontConfig {
            registry: reg.clone(),
            plain: ingress_bind(),
            tls: ingress_tls_bind(),
            keys: (INGRESS_KEY, INGRESS_TLS_KEY),
            ca_dir: ca_dir.to_path_buf(),
            ca_check_every: CA_CHECK_EVERY,
            log: Arc::new(|_| {}),
            places: places(doze_os::process::open_files_limit()),
            waits: Waits::default(),
            conns: None,
        }
    }

    /// The network daemon's own front door: at `gateway`, on ports the system picks, so it takes no port anyone else
    /// wants (a container's `-p 80:80`, a web server of the person's) and never competes with a program for the
    /// machine's 80 and 443. The daemon's table sends a name's 80 and 443 here while no program holds those
    /// (`table.rs`), so `http://web.containers.doze` works with nothing of doze running but the daemon.
    pub fn for_netd(reg: &Registry, ca_dir: &Path, gateway: std::net::Ipv4Addr) -> FrontConfig {
        FrontConfig {
            plain: format!("{gateway}:0"),
            tls: format!("{gateway}:0"),
            keys: (INGRESS_NETD_KEY, INGRESS_NETD_TLS_KEY),
            ..FrontConfig::for_zone(reg, ca_dir)
        }
    }
}

/// The front door while this process holds its ports. Like the resolver it never fails: standing by is normal.
#[derive(Debug)]
pub struct FrontDoor {
    stop: watch::Sender<bool>,
    bound: watch::Receiver<bool>,
    tasks: Vec<JoinHandle<()>>,
}

/// Starts fronting (inside a tokio runtime).
pub fn serve(cfg: FrontConfig) -> FrontDoor {
    let (stop, stop_rx) = watch::channel(false);
    let (bound_tx, bound) = watch::channel(false);
    let certs = Arc::new(Certs::new(
        cfg.registry.clone(),
        CaSource::new(&cfg.ca_dir, cfg.ca_check_every),
    ));
    let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map(|b| {
        let mut c = b
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Chosen(None)));
        c.alpn_protocols = vec![b"http/1.1".to_vec()];
        Tls {
            base: Arc::new(c),
            certs,
            said: Arc::default(),
        }
    })
    .ok();
    let room = Room::new(cfg.places, cfg.waits);
    let plain = doze_os::task::spawn(hold(
        cfg.clone(),
        room.clone(),
        Port {
            bind: cfg.plain.clone(),
            key: cfg.keys.0,
            tls: None,
        },
        stop_rx.clone(),
        Some(bound_tx),
    ));
    let mut tasks = vec![plain];
    if let Some(acceptor) = tls {
        tasks.push(doze_os::task::spawn(hold(
            cfg.clone(),
            room,
            Port {
                bind: cfg.tls.clone(),
                key: cfg.keys.1,
                tls: Some(acceptor),
            },
            stop_rx,
            None,
        )));
    }
    FrontDoor { stop, bound, tasks }
}

impl FrontDoor {
    /// Whether this process holds the plain port within `within`.
    pub async fn bound(&mut self, within: Duration) -> bool {
        tokio::time::timeout(within, self.bound.wait_for(|b| *b))
            .await
            .is_ok_and(|r| r.is_ok())
    }

    /// Stops fronting and releases the ports for a peer to take.
    pub async fn close(self) {
        let _ = self.stop.send(true);
        for t in self.tasks {
            let _ = t.await;
        }
    }
}

/// One of the front door's two ports: where it is bound, the registry's key its holder is recorded under, and the
/// certificates for the one that speaks https.
struct Port {
    bind: String,
    key: &'static str,
    tls: Option<Tls>,
}

/// Takes its `bind` when free and serves on it until stopped, standing by and trying again while someone has it.
async fn hold(
    cfg: FrontConfig,
    room: Room,
    Port { bind, key, tls }: Port,
    mut stop: watch::Receiver<bool>,
    bound: Option<watch::Sender<bool>>,
) {
    let mut announced = false;
    let mut standby = Standby::new(Some(cfg.registry.path()));
    loop {
        // IPv4 explicitly: `:80` takes the IPv6 wildcard, which macOS hands over even while another program holds
        // IPv4 0.0.0.0:80, leaving a socket no client reaches.
        match TcpListener::bind(&bind).await {
            Ok(listener) => {
                // Where it is, when the system picked the port: that is what the record is for.
                let at = match listener.local_addr() {
                    Ok(a) if bind.ends_with(":0") => a.to_string(),
                    _ => bind.clone(),
                };
                let _ = cfg.registry.claim_holder(key, &at);
                if let Some(b) = &bound {
                    let _ = b.send(true);
                }
                (cfg.log)(format!("names: fronting {SUFFIX} on {at}"));
                announced = false;
                accept_until_stopped(&cfg, &room, &listener, tls.as_ref(), &mut stop).await;
                // Only this listener's own record, while it still holds the port (see the resolver's `run`).
                let _ = cfg.registry.release_holder(key, &at);
                if *stop.borrow() {
                    return;
                }
            }
            Err(e) if !announced => {
                announced = true;
                (cfg.log)(why_not(&cfg.registry, &bind, key, &e));
            }
            Err(_) => {}
        }
        if standby.wait(&mut stop).await {
            return;
        }
    }
}

fn why_not(reg: &Registry, bind: &str, key: &str, e: &std::io::Error) -> String {
    if e.kind() != std::io::ErrorKind::AddrInUse {
        // On Linux usually the privileged-port sysctl, which setup applies.
        return format!("names: cannot bind {bind} ({e}); names will need their port");
    }
    match reg.snapshot().remove(key) {
        Some(h) => format!(
            "names: {} is fronting {bind} (pid {}); standing by",
            h.owner, h.pid
        ),
        // Something else answers doze names with its own site there, which reads as doze serving the wrong thing.
        None => format!(
            "names: something other than doze holds {bind}, so {SUFFIX} names cannot be port-less there; they \
             still work with their port. Stop it, or use the port-ful URL"
        ),
    }
}

/// What a connection holds while it is open, and what it becomes after an upgrade holds with it.
#[derive(Debug)]
pub(crate) struct Place {
    _room: OwnedSemaphorePermit,
    _open: Option<Opened>,
}

async fn accept_until_stopped(
    cfg: &FrontConfig,
    room: &Room,
    listener: &TcpListener,
    tls: Option<&Tls>,
    stop: &mut watch::Receiver<bool>,
) {
    let private = listener.local_addr().map_or(0, |a| a.port());
    let public = if tls.is_some() { 443 } else { 80 };
    loop {
        // The place first: with none, the connection waits in the system's queue, where it takes no file of ours.
        let accepted = tokio::select! {
            _ = stop.changed() => return,
            r = async {
                let place = room.place().await;
                (place, listener.accept().await)
            } => r,
        };
        let (stream, peer, place) = match accepted {
            (Some(place), Ok((stream, peer))) => (stream, peer, place),
            _ => {
                tokio::select! {
                    _ = stop.changed() => return,
                    () = tokio::time::sleep(room.waits.refused) => continue,
                }
            }
        };
        let open = cfg.conns.as_ref();
        let door = Door {
            reg: cfg.registry.clone(),
            room: room.clone(),
            peer: peer.ip(),
            place: Arc::new(Place {
                _room: place,
                _open: open.and_then(|c| c.opened(peer, public, private)),
            }),
        };
        match tls.cloned() {
            None => doze_os::task::spawn(door.serve(stream, false)),
            Some(tls) => doze_os::task::spawn(secured(door, stream, tls, cfg.log.clone())),
        };
    }
}

/// One connection at the front door.
struct Door {
    reg: Registry,
    room: Room,
    peer: std::net::IpAddr,
    place: Arc<Place>,
}

impl Door {
    /// Answers the connection's requests until it ends, says nothing for too long, or, with no request under way, is
    /// let go to make room.
    async fn serve<I>(self, io: I, tls: bool)
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let Door {
            reg,
            room,
            peer,
            place,
        } = self;
        let crowded = room.crowded();
        let service = service_fn(move |req| {
            let (reg, place) = (reg.clone(), place.clone());
            async move {
                Ok::<_, std::convert::Infallible>(
                    crate::proxy::handle(reg, req, peer, tls, place).await,
                )
            }
        });
        let conn = hyper::server::conn::http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(room.waits.headers)
            .serve_connection(TokioIo::new(io), service)
            .with_upgrades();
        tokio::pin!(conn);
        tokio::select! {
            _ = conn.as_mut() => return,
            () = crowded => conn.as_mut().graceful_shutdown(),
        }
        let _ = conn.await;
    }
}

/// The https side of a connection: the handshake, with the certificate of the name it asks for, then its requests.
async fn secured(door: Door, stream: TcpStream, tls: Tls, log: Log) {
    // Only this machine gets a handshake: a LAN peer learns nothing, not even which names are domains.
    if !crate::on_this_machine(door.peer) {
        return;
    }
    let within = door.room.waits.handshake;
    let hello = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), stream);
    let Ok(Ok(start)) = tokio::time::timeout(within, hello).await else {
        return;
    };
    let chosen = match start.client_hello().server_name().map(str::to_owned) {
        Some(name) => certificate(&tls, name, &log).await,
        None => None,
    };
    // No certificate: the handshake goes on to fail with an alert the client can read, as before.
    let mut cfg = (*tls.base).clone();
    cfg.cert_resolver = Arc::new(Chosen(chosen));
    if let Ok(Ok(s)) = tokio::time::timeout(within, start.into_stream(Arc::new(cfg))).await {
        door.serve(s, true).await;
    }
}

/// The certificate for `name`. The client of a name that has none sees only an alert; the log says which and why.
async fn certificate(
    tls: &Tls,
    name: String,
    log: &Log,
) -> Option<Arc<rustls::sign::CertifiedKey>> {
    let (certs, asked) = (tls.certs.clone(), name.clone());
    match doze_os::task::blocking(move || certs.choose(&asked)).await {
        Ok(Ok(c)) => Some(c),
        Ok(Err(why)) => {
            if tls.first_refusal(&name) {
                log(refusal_line(&name, &why));
            }
            None
        }
        Err(_) => None,
    }
}

#[cfg(test)]
#[path = "front_door_crowd_tests.rs"]
mod crowd_tests;
