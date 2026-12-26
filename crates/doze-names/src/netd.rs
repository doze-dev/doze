//! The network daemon (feature `netd`, so programs that only claim names do not carry the tunnel).
//!
//! On macOS it is the one process that makes every address in the block reachable (`pool.rs` says why there is one,
//! `nat.rs` what it does to a packet). launchd starts it as root, because opening a tunnel and adding a route need
//! root; it does those two things, gives up root for good, and from then on only reads the registry and copies packets
//! as the user who ran setup.
//!
//! On every system it also holds the zone's resolver, and is its preferred holder ([`crate::prefer`]). A routed
//! domain (`/etc/resolver/dev.acme.com`) points here for as long as the route exists; with doze fully down the route
//! used to point at a port nobody listened on, so the real dev.acme.com was unreachable until a stack came up. The
//! daemon runs from boot and joins the same take-over loop as every program, but a program stands back while the
//! daemon serving its home answers, and hands back the socket it took while the daemon was away when the daemon starts
//! again (its file, written as it starts, is the signal). On Linux that is all it does: a name's address is local
//! there, and the daemon runs as the user from the start.

use crate::door_conns::{DoorConns, Through};
use crate::front_door::FrontConfig;
use crate::nat::{packet_len, translate_in};
use crate::pool::Net;
use crate::prefer::{NETD_RESOLVER_FILE, remove_resolver_file, write_resolver_file};
use crate::resolver::{ResolverConfig, serve};
use crate::table::TableCache;
use crate::{Error, Registry};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How the daemon signs the registry while it serves the resolver: what a peer logs when it stands by.
pub const OWNER: &str = crate::prefer::NETD_OWNER;

/// Goes into the daemon's job (launchd plist, systemd unit), so a build whose daemon differs from the installed one
/// installs again. Go's were 2 (Linux) and 3 (macOS: reads `names.ports.json`); 4 also forwards https to the front door;
/// 5 (macOS) and 3 (Linux), 2026-11-26: negative answers carry the zone's SOA (the daemon is the resolver from boot,
/// so nothing else would send it), and on macOS the table follows the registry by an event instead of a 1 s ticker,
/// and a new connection to a service that died without writing is refused at once. 6 (macOS), 2026-11-29: a block another
/// program holds is waited out in the process ([`wait_for_block`]), not a failed start launchd repeats every 10 s, and
/// setup installs the repair helper (`crate::fixd`) beside it. 7 (macOS) and 4 (Linux), 2026-12-05: the daemon is the
/// preferred holder of the resolver ([`crate::prefer`]): it records itself in [`NETD_RESOLVER_FILE`] and removes it
/// when asked to stop. 8 (macOS), 2026-12-12: UDP is translated as TCP is, a datagram to a port nobody registered
/// is answered with an ICMP port unreachable, ICMP errors about translated packets are turned round, and UDP fragments
/// pass (`crate::nat_udp`; docs/port/names/reachability.md). 9 (macOS), 2026-12-26: the daemon fronts the names itself
/// while no program does ([`FrontConfig::for_netd`]), so `http://web.containers.doze` and `https://` work on a machine
/// with the containers engine alone, and its job lets it open 4096 files.
///
/// It is also what orders two helpers: setup never puts a lower one over a higher one (`setup::NetdState::Newer`), so
/// whatever the daemon or the repair helper does differently has to raise it.
pub const VERSION_LINUX: &str = "4";
pub const VERSION_DARWIN: &str = "9";

/// The file beside the registry naming the daemon that serves it.
pub const SERVING_FILE: &str = crate::listen::NETD_SERVING_FILE;

const MTU: u16 = 16384;
/// For what the registry cannot say: a service that died without writing. Not a heartbeat: the table follows the
/// files by an event ([`TableCache::follow`]) and a check at every new connection, and a process that died is pruned (and
/// the file written, which is an event) by the next program that reads the registry, the resolver at the next lookup
/// among them; and a new connection to it finds its process gone ([`TableCache::check_connection`]) and is refused.
/// What is left is a connection already open, whose packets go on to the dead process's private port for up to this
/// long: the kernel refuses them unless something else has bound that port meanwhile. Was 1 s, a wakeup every second
/// of every day for that one case.
const TABLE_REFRESH: Duration = Duration::from_secs(60);
/// Where the registry's folder cannot be watched (it is missing, or the system has no events for it): Go's ticker.
const TABLE_POLL: Duration = Duration::from_secs(1);

fn fail(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Io(std::io::Error::other(format!("netd: {what}: {e}")))
}

/// The macOS daemon: tunnel, route, drop to `uid`/`gid`, then translate until killed. `registry` is the user's
/// `names.json`.
///
/// When another program already routes the address block (a VPN at boot or after a wake, say), the daemon says so
/// once and waits in the process for it to be free ([`wait_for_block`]), then starts: .doze comes back on its own
/// when the VPN goes, with no kick and no doctor. It used to fail, and launchd started it again every 10 s for as long
/// as the block was held. Its job keeps it alive, so a crash still restarts it.
pub fn run_translating(registry: &Path, uid: u32, gid: u32) -> Result<(), Error> {
    let net = Net::native();
    let probe = net.at(crate::pool::DYNAMIC_BASE).to_string();
    wait_for_block(
        &net.cidr(),
        &|| route_owner(&run_route(&["-n", "get", &probe])),
        &std::thread::sleep,
        &|l| doze_os::log_line::line(format_args!("{l}")),
    );
    let gw = net.gateway();
    let dev = tun_rs::DeviceBuilder::new()
        .ipv4(gw, 32, Some(gw))
        .mtu(MTU)
        .build_sync()
        .map_err(|e| fail("open the interface", e))?;
    let ifname = dev.name().map_err(|e| fail("name the interface", e))?;
    let out = std::process::Command::new("/sbin/route")
        .args(["-n", "add", "-net", &net.cidr(), "-interface", &ifname])
        .output()?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(fail("route add", msg));
    }
    // Root's work is done. Everything from here reads a file the user owns and handles the user's own packets.
    doze_os::privilege::drop_root(uid, gid).map_err(|e| fail("drop root", e))?;
    doze_os::log_line::line(format_args!(
        "netd: {} on {ifname}, translating from {} as uid {uid}",
        net.cidr(),
        registry.display()
    ));
    write_serving(registry);
    let conns = Arc::new(DoorConns::default());
    serve_zone(registry, Some((gw, Arc::clone(&conns))))?;
    let cache = Arc::new(TableCache::new(registry, net));
    let watcher = Arc::clone(&cache);
    let dir = registry.parent().unwrap_or(Path::new(".")).to_path_buf();
    std::thread::spawn(move || watcher.follow(&dir, TABLE_REFRESH, TABLE_POLL));
    carry(&dev, gw, &cache, &conns)
}

/// The packet loop: each one the interface hands over is translated and handed back, until the interface fails.
fn carry(
    dev: &tun_rs::SyncDevice,
    gw: std::net::Ipv4Addr,
    cache: &TableCache,
    conns: &DoorConns,
) -> Result<(), Error> {
    let mut buf = vec![0u8; 65535];
    // The table is taken again only when it was rebuilt, not per packet.
    let mut seen = cache.generation();
    let mut table = cache.current();
    let mut unreachables = crate::nat_udp::Unreachables::default();
    loop {
        let n = match dev.recv(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(fail("read", e)),
        };
        let Some(p) = buf.get_mut(..n) else { continue };
        // A new connection: checked against the files and against its service's process (`check_connection`).
        if first_packet(p)
            && let Some(v) = p.get(16..20).and_then(|d| <[u8; 4]>::try_from(d).ok())
        {
            cache.check_connection(v);
            if let Some(client) = client_port(p) {
                conns.reopened(v, client);
            }
        }
        if cache.generation() != seen {
            seen = cache.generation();
            table = cache.current();
        }
        let through = Through {
            table: &table,
            conns,
        };
        if !translate_in(&mut buf, n, gw.octets(), &through) {
            continue;
        }
        let len = packet_len(&buf);
        if crate::nat_udp::is_unreachable(&buf) && !unreachables.allow(std::time::Instant::now()) {
            continue;
        }
        if let Some(out) = buf.get(..len)
            && let Err(e) = dev.send(out)
            && e.raw_os_error() != Some(NO_BUFFERS)
        {
            return Err(fail("write", e));
        }
    }
}

/// ENOBUFS on macOS: the interface's queue is full; the packet is lost and TCP sends it again.
const NO_BUFFERS: i32 = 55;

/// The Linux daemon: the zone's resolver alone, as the user (the systemd unit says who), until killed.
pub fn run_zone(registry: &Path) -> Result<(), Error> {
    if doze_os::privilege::is_privileged()? {
        return Err(fail(
            "start",
            "runs as the user whose zone it answers, never as root (the unit says who)",
        ));
    }
    doze_os::log_line::line(format_args!(
        "netd: answering the zone from {} on {}",
        registry.display(),
        crate::resolver_addr()
    ));
    serve_zone(registry, None)?;
    loop {
        std::thread::park();
    }
}

/// Starts the resolver on a thread of its own, from the registry at `registry`, standing by while a doze program holds
/// it until that program hands it back. The address is the zone's, read from the environment like every peer's: a
/// daemon started by hand for a private zone has to be given that zone's `DOZE_ZONE_RESOLVER`, or it serves the real
/// one from the wrong file.
///
/// [`NETD_RESOLVER_FILE`] is written before the resolver starts: the write wakes a program holding the socket, which
/// lets go, and the daemon, standing by, takes it at the registry write that letting go makes. Asked to stop (launchd's
/// SIGTERM), it removes the file before it exits, which wakes the programs to take over at once.
///
/// With `gateway` (macOS, where the daemon translates every name) it also fronts the names there
/// ([`FrontConfig::for_netd`]), on the same thread: idle, two sockets nobody connects to.
fn serve_zone(
    registry: &Path,
    gateway: Option<(std::net::Ipv4Addr, Arc<DoorConns>)>,
) -> Result<(), Error> {
    let file = registry
        .parent()
        .unwrap_or(Path::new("."))
        .join(NETD_RESOLVER_FILE);
    let cfg = zone_config(registry);
    let front = gateway.map(|(gw, conns)| {
        let mut cfg = front_config(registry, gw);
        cfg.conns = Some(conns);
        cfg
    });
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    std::thread::spawn(move || {
        rt.block_on(async move {
            let stop = doze_os::signal::install();
            if let Err(e) = write_resolver_file(&file, &cfg.addr) {
                doze_os::log_line::line(format_args!("netd: cannot record that it serves {} ({e}); programs will not leave it the resolver", file.display()));
            }
            let _resolver = serve(cfg);
            let _front = front.map(crate::front_door::serve);
            match stop {
                Ok(stop) => {
                    let _ = stop.requested().await;
                    remove_resolver_file(&file);
                    doze_os::log_line::line(format_args!("netd: asked to stop"));
                    std::process::exit(0);
                }
                Err(e) => {
                    doze_os::log_line::line(format_args!("netd: cannot catch a stop ({e}); {} stays when it is stopped", file.display()));
                    std::future::pending::<()>().await;
                }
            }
        });
    });
    Ok(())
}

/// The daemon's resolver: the zone from the registry at `registry`, signed as [`OWNER`], logging to stderr.
pub fn zone_config(registry: &Path) -> ResolverConfig {
    let home = registry.parent().unwrap_or(Path::new("."));
    let mut cfg = ResolverConfig::from_registry(&Registry::open(home, OWNER));
    cfg.log = Arc::new(|line| doze_os::log_line::line(format_args!("netd: {line}")));
    cfg
}

/// The daemon's front door at `gateway`: the names in the registry at `registry`, the authority beside it.
pub fn front_config(registry: &Path, gateway: std::net::Ipv4Addr) -> FrontConfig {
    let home = registry.parent().unwrap_or(Path::new("."));
    let reg = Registry::open(home, OWNER);
    let mut cfg = FrontConfig::for_netd(&reg, &crate::ca::ca_dir(home), gateway);
    cfg.log = Arc::new(|line| doze_os::log_line::line(format_args!("netd: {line}")));
    cfg
}

/// A whole program's turn as the daemon, for one that carries it ([`crate::HELPER_ARG`]): the arguments its job gives
/// (`<registry> [<uid> <gid>]`: on macOS the person to drop to, on Linux none), and the exit code. It must run
/// before anything else in the process (no logging, no runtime). `program` and `setup` are for its usage line.
pub fn main(args: &[std::ffi::OsString], program: &str, setup: &str) -> u8 {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let usage = || {
        eprintln!(
            "usage: {program} {} <registry> [<uid> <gid>] (started by the job {setup} installs)",
            crate::HELPER_ARG
        );
        2
    };
    let result = match args.as_slice() {
        [registry, uid, gid] => match (uid.parse(), gid.parse()) {
            (Ok(uid), Ok(gid)) => run_translating(registry.as_ref(), uid, gid),
            _ => return usage(),
        },
        [registry] => run_zone(registry.as_ref()),
        _ => return usage(),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("doze network daemon: {e}");
            1
        }
    }
}

/// Whether `p` opens a TCP connection (a SYN without ACK): the moment the table is checked against the files.
pub fn first_packet(p: &[u8]) -> bool {
    let Some(first) = p.first() else { return false };
    let ihl = usize::from(first & 0x0f) * 4;
    p.get(9) == Some(&6) && p.get(ihl + 13).is_some_and(|f| f & 0x12 == 0x02)
}

/// The port a TCP packet comes from.
fn client_port(p: &[u8]) -> Option<u16> {
    let ihl = usize::from(p.first()? & 0x0f) * 4;
    crate::nat::u16_at(p, ihl)
}

fn run_route(args: &[&str]) -> String {
    std::process::Command::new("/sbin/route")
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// What the daemon says when another program holds the block, and exits cleanly.
pub fn held_line(cidr: &str, owner: &str) -> String {
    format!(
        "netd: {cidr} is already routed ({owner}): another program uses the block; waiting for it to be free (looking \
         every {}-{} s), then starting",
        HELD_FIRST.as_secs(),
        HELD_MAX.as_secs()
    )
}

/// The first wait between looks at a held block, doubled after each look up to [`HELD_MAX`].
pub const HELD_FIRST: Duration = Duration::from_secs(10);
/// The longest wait between looks at a held block.
pub const HELD_MAX: Duration = Duration::from_secs(60);

/// Waits until `owner` says the block is free (`None`), sleeping [`HELD_FIRST`] and then twice as long each time
/// up to [`HELD_MAX`]. Says once who holds it (again only if that changes), and once that it is free. Returns how
/// many looks it took.
pub fn wait_for_block(
    cidr: &str,
    owner: &dyn Fn() -> Option<String>,
    sleep: &dyn Fn(Duration),
    log: &dyn Fn(String),
) -> u32 {
    let (mut wait, mut said, mut looks) = (HELD_FIRST, None::<String>, 0);
    loop {
        looks += 1;
        match owner() {
            None => {
                if said.is_some() {
                    log(format!("netd: {cidr} is free now; starting"));
                }
                return looks;
            }
            Some(o) => {
                if said.as_deref() != Some(o.as_str()) {
                    log(held_line(cidr, &o));
                    said = Some(o);
                }
                sleep(wait);
                wait = (wait * 2).min(HELD_MAX);
            }
        }
    }
}

/// What `route -n get <ip>` says the address is routed to, when that is more specific than the default route; `None`
/// when the block is free to take.
pub fn route_owner(output: &str) -> Option<String> {
    let field = |key: &str| {
        output.lines().find_map(|line| {
            let (k, v) = line.trim().split_once(':')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
    };
    let dest = field("destination").filter(|d| d != "default")?;
    Some(format!(
        "{dest} on {}",
        field("interface").unwrap_or_default()
    ))
}

/// Records which home this daemon serves, where that home's programs look (a daemon started by hand is found the same
/// way as launchd's). Best effort: the daemon works without it.
fn write_serving(registry: &Path) {
    let Some(dir) = registry.parent() else { return };
    let pid = format!("{}\n", std::process::id());
    if let Err(e) = std::fs::write(dir.join(SERVING_FILE), pid) {
        doze_os::log_line::line(format_args!(
            "netd: cannot record that it serves {}: {e}",
            registry.display()
        ));
    }
}

#[cfg(test)]
#[path = "netd_tests.rs"]
mod tests;
