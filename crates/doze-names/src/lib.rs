//! `.doze`, the local naming zone shared by every doze program: the doze CLI, doze-aws and doze-kafka
//! (docs/port/names/PLAN.md). A port of the Go package `doze-names`, which is its specification: the comments that
//! carry a measured reason say so and keep it.
//!
//! No program owns the zone. Each writes its names into a registry under the shared home, and whichever binds the
//! resolver first answers for all of them; if it exits, the next takes over. Install order does not matter.
//!
//! Two tiers of name. An apex name (`aws.doze`, `kafka.doze`) means "the one on this machine": it needs no stack,
//! which is what makes it right for a standalone doze-aws, and it is first-come; a second claimant is told who holds
//! it. A qualified name (`<service>.<stack>.doze`) belongs to a stack and is never contested, so a stack that loses
//! the apex race still has a working address.
//!
//! Every name resolves to an address of its own ([`pool`]), which is what lets each service hold its canonical port:
//! every Kafka on 9092, every local AWS on 80.
//!
//! Two halves, by feature. `claim` is what a program that only holds names needs (the registry, claims, routes,
//! translated ports and listeners): std, serde and doze-os, no async runtime, so the containers engine (threads and
//! blocking I/O) can claim its containers' names. `serve`, the default, adds what serves the zone: the resolver, the
//! front door, the certificate authority and the trust store, on tokio, hyper, rustls and p256.

#[cfg(feature = "serve")]
mod bundle;
// The stand-in keychain answers every trust question it is asked: a build that ships must never carry it.
#[cfg(all(feature = "fake-store", not(debug_assertions)))]
compile_error!(
    "doze-names: feature `fake-store` is for tests only and must never be in a release build"
);

pub mod also;
#[cfg(feature = "serve")]
pub mod ca;
#[cfg(feature = "serve")]
mod ca_cert;
#[cfg(feature = "serve")]
pub mod ca_files;
#[cfg(feature = "serve")]
pub mod ca_history;
#[cfg(feature = "serve")]
mod ca_leaf;
#[cfg(feature = "serve")]
pub mod ca_roots;
#[cfg(feature = "serve")]
mod ca_under;
#[cfg(feature = "serve")]
pub mod certs;
pub mod claims;
pub mod domains;
#[cfg(feature = "serve")]
pub mod door_conns;
pub mod error;
#[cfg(feature = "serve")]
pub mod fixd;
#[cfg(feature = "serve")]
pub mod fixd_client;
#[cfg(feature = "serve")]
pub mod fixed;
pub mod front;
#[cfg(feature = "serve")]
pub mod front_door;
#[cfg(feature = "serve")]
pub mod helper_build;
pub mod here;
#[cfg(feature = "serve")]
mod index;
#[cfg(feature = "serve")]
pub mod known_homes;
pub mod labels;
#[cfg(feature = "serve")]
pub mod leftovers;
pub mod listen;
pub mod nat;
pub mod nat_udp;
#[cfg(feature = "netd")]
pub mod netd;
pub mod peek;
pub mod pool;
pub mod ports;
#[cfg(feature = "serve")]
pub mod prefer;
pub mod prewake;
#[cfg(feature = "serve")]
mod proxy;
pub mod registry;
pub mod resolvconf;
#[cfg(feature = "serve")]
pub mod resolver;
#[cfg(feature = "serve")]
mod room;
#[cfg(feature = "serve")]
pub mod routes;
#[cfg(feature = "serve")]
pub mod settle;
#[cfg(feature = "setup")]
pub mod setup;
#[cfg(feature = "serve")]
mod standby;
pub mod table;
#[cfg(feature = "serve")]
mod tls_unchecked;
#[cfg(feature = "serve")]
pub mod trust_store;
#[cfg(feature = "serve")]
pub mod unread;
#[cfg(feature = "serve")]
pub mod upstream;
pub mod users;
pub(crate) mod wire;

pub use claims::{Lease, StackLease};
pub use error::Error;
pub use here::Here;
pub use listen::{Forwarding, Listener, UdpListener, pool_usable, zone_usable};
pub use peek::{Peek, peek, unread};
pub use pool::Net;
pub use registry::{Entry, Registry};

use std::path::PathBuf;

/// The private top-level domain every doze name lives under.
pub const SUFFIX: &str = "doze";

/// Where the resolver listens on Linux: deliberately not a loopback address. systemd-resolved refuses loopback
/// addresses as DNS servers ("Invalid DNS server address") and the loopback interface too, so setup gives the
/// resolver an address of its own on a dummy interface, as Tailscale does with 100.100.100.100. 192.0.2.0/24 is
/// TEST-NET-1 (RFC 5737), never on a real network.
pub const RESOLVER_IP: &str = "192.0.2.53";
/// The dummy interface that carries [`RESOLVER_IP`] on Linux.
pub const RESOLVER_IFACE: &str = "doze0";
/// The resolver's port: deliberately not 53. systemd-resolved holds 53 on the wildcard (measured on Ubuntu with
/// systemd 255: 0.0.0.0:53, 127.0.0.53:53 and 127.0.0.54:53 all in use), and systemd-resolved (since v249,
/// `DNS=addr:port`) and dnsmasq (`server=/zone/addr#port`) both take a port.
pub const RESOLVER_PORT: u16 = 5323;
/// Where the resolver listens on Windows, on port 53: the Name Resolution Policy Table sends a namespace to server
/// addresses only (`Add-DnsClientNrptRule -NameServers` takes no port; the `host:port` form Microsoft documents is the
/// DirectAccess proxy's), so the zone's server must be on 53, and an address of its own in 127/8 keeps it clear of
/// anything on 127.0.0.1. Windows has no privileged ports, so binding it needs nothing.
pub const RESOLVER_IP_WINDOWS: &str = "127.0.0.53";
/// The first argument that makes a doze program run as the network daemon: setup installs a copy of the program and
/// starts it with this (Go's `helperArg`, the same word, so either language's daemon reads the other's job).
pub const HELPER_ARG: &str = "__doze-netd";

/// Moves the zone's DNS server, for a zone that must not touch the machine's real one (a test, two zones side by
/// side). With [`ENV_HOME`] and the ingress variables it makes a zone private; every program in it must be given the
/// same values.
pub const ENV_RESOLVER: &str = "DOZE_ZONE_RESOLVER";
/// Moves the http front door, e.g. `127.0.0.1:18080`.
pub const ENV_INGRESS: &str = "DOZE_ZONE_INGRESS";
/// Moves the https front door, e.g. `127.0.0.1:18443`.
pub const ENV_INGRESS_TLS: &str = "DOZE_ZONE_INGRESS_TLS";
/// The shared doze home, as doze core names it.
pub const ENV_HOME: &str = "DOZE_HOME";
/// Turns the zone off for every doze program at once: `DOZE_ZONE=off` (or 0, false, no). A stack takes `on` (or 1, true,
/// yes) for "this machine leads the names here", and does not look for itself ([`here`]).
pub const ENV_ZONE: &str = "DOZE_ZONE";

/// Which tier a name is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    /// `aws.doze`: machine-wide, first-come.
    Apex,
    /// `cloud.shop.doze`: a stack's own.
    Qualified,
    /// `dev.acme.com`: a name outside the zone an app declared ([`domains`]).
    Domain,
}

impl Tier {
    /// The spelling in the registry file.
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Apex => "apex",
            Tier::Qualified => "qualified",
            Tier::Domain => "domain",
        }
    }

    /// The tier the registry file spells `s`; an unknown spelling is a qualified name, the commonest.
    pub fn parse(s: &str) -> Tier {
        match s {
            "apex" => Tier::Apex,
            "domain" => Tier::Domain,
            _ => Tier::Qualified,
        }
    }
}

/// A host in the zone (or a declared domain), and its tier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Name {
    pub host: String,
    pub tier: Tier,
}

impl Name {
    /// The machine-wide name for a service: `apex("aws")` is `aws.doze`.
    pub fn apex(service: &str) -> Name {
        Name {
            host: format!("{}.{SUFFIX}", label(service)),
            tier: Tier::Apex,
        }
    }

    /// A stack service's name: `qualified("cloud", "shop")` is `cloud.shop.doze`.
    pub fn qualified(service: &str, stack: &str) -> Name {
        Name {
            host: format!("{}.{}.{SUFFIX}", label(service), label(stack)),
            tier: Tier::Qualified,
        }
    }

    /// The first label: the key into the apex table.
    pub(crate) fn service(&self) -> &str {
        self.host.split('.').next().unwrap_or_default()
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.host)
    }
}

/// Whether a host belongs to the zone.
pub fn in_zone(host: &str) -> bool {
    let h = normalize(host);
    h == SUFFIX || h.ends_with(&format!(".{SUFFIX}"))
}

/// One DNS label, sanitised: lowercase, `[a-z0-9-]`, no leading or trailing dash. The same rule as doze core's, so a
/// name means the same thing in both.
pub fn label(s: &str) -> String {
    let mapped: String = s
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .collect();
    mapped.trim_matches('-').to_string()
}

/// A host as names are compared: no trailing dots, ASCII lowercase (how a resolver receives names).
pub(crate) fn normalize(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// The doze home every program shares, as doze-os resolves it (`$DOZE_HOME`, else the platform's place). The programs
/// must agree on it or they will not see each other's names, which is why it is decided in one place.
pub fn home() -> PathBuf {
    doze_os::home::doze_home().unwrap_or_else(|_| PathBuf::from(format!(".{SUFFIX}")))
}

/// The doze root certificate's file under a doze home (`<home>/ca/root.crt`), made or not: for a program that only
/// claims names and hands the root on, as the containers engine does into a container that asks to trust it. The
/// authority itself is [`ca`] (feature `serve`), which writes the file there.
pub fn ca_root_file(home: &std::path::Path) -> PathBuf {
    home.join(CA_DIR).join(ROOT_FILE)
}

/// The authority's folder under a doze home.
pub const CA_DIR: &str = "ca";
/// The root certificate's file in the authority's folder.
pub const ROOT_FILE: &str = "root.crt";

/// The routes file under the doze home: the domains each stack routes and trusts (`routes`, feature `serve`).
pub const ROUTES_FILE: &str = "routes.json";

/// macOS's per-domain resolver folder, where setup writes the zone's route.
pub const MAC_RESOLVER_DIR: &str = "/etc/resolver";

/// macOS: the network daemon's launchd job, which says whose names it serves.
pub const MAC_NETD_JOB: &str = "/Library/LaunchDaemons/dev.doze.netd.plist";

/// Where names' machine state lives, for a watcher that asks doctor again when it changes (the app): the names and
/// routes files under the doze home, the authority's folder, and on macOS the resolver folder. Files and folders.
pub fn machine_spots(home: &std::path::Path) -> Vec<PathBuf> {
    let mut spots = vec![
        home.join(registry::FILE_NAME),
        home.join(ROUTES_FILE),
        home.join(CA_DIR),
    ];
    if cfg!(target_os = "macos") {
        spots.push(PathBuf::from(MAC_RESOLVER_DIR));
    }
    spots
}

/// Whether the zone has been switched off with [`ENV_ZONE`].
pub fn disabled() -> bool {
    here::Switch::here() == here::Switch::Off
}

/// Whether a [`ENV_ZONE`] value switches the zone off (`off`, `0`, `false`, `no`; Go `names.Disabled`): for a caller
/// that was handed the environment rather than reading its own (doctor).
pub fn disabled_by(value: Option<&str>) -> bool {
    here::Switch::of(value) == here::Switch::Off
}

/// Whether the zone is where the machine has it, whatever the environment says.
static MACHINES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From now on this process has the zone where the machine has it: [`ENV_RESOLVER`], [`ENV_INGRESS`] and
/// [`ENV_INGRESS_TLS`] move nothing. For a daemon that serves every project and is started by any one of them, whose
/// shell says nothing for the others.
pub fn use_the_machines() {
    MACHINES.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Where the environment's `var` moves a part of the zone; `None`: nowhere.
fn moved_to(var: &str) -> Option<String> {
    if MACHINES.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    let to = std::env::var(var).ok()?;
    let to = to.trim();
    (!to.is_empty()).then(|| to.to_owned())
}

/// Where the resolver listens: [`ENV_RESOLVER`] if set; on Linux [`RESOLVER_IP`] (systemd-resolved will not take a
/// loopback server) and on macOS 127.0.0.1, both on [`RESOLVER_PORT`]; on Windows [`RESOLVER_IP_WINDOWS`] on 53.
pub fn resolver_addr() -> String {
    if let Some(a) = moved_to(ENV_RESOLVER) {
        return a;
    }
    if cfg!(target_os = "windows") {
        return format!("{RESOLVER_IP_WINDOWS}:53");
    }
    let ip = if cfg!(target_os = "linux") {
        RESOLVER_IP
    } else {
        "127.0.0.1"
    };
    format!("{ip}:{RESOLVER_PORT}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_labels_as_go_writes_them() {
        assert_eq!(Name::apex("aws").host, "aws.doze");
        assert_eq!(
            Name::qualified("Cloud API", "Shop_1").host,
            "cloud-api.shop-1.doze"
        );
        assert_eq!(label("--Web--"), "web");
        assert!(in_zone("AWS.Doze."));
        assert!(in_zone("doze"));
        assert!(!in_zone("aws.doze.evil.com"));
        assert!(!in_zone("dozer"));
    }

    #[cfg(feature = "serve")]
    #[test]
    fn the_root_file_is_the_authoritys() {
        let home = std::path::Path::new("/h");
        assert_eq!(ca_root_file(home), ca::root_file(&ca::ca_dir(home)));
    }
}

/// The parsers, for the fuzz targets (crates/doze-names/fuzz); not an API.
#[doc(hidden)]
pub mod fuzzing {
    #[cfg(feature = "serve")]
    pub use crate::bundle::pem_blocks;
    pub use crate::resolvconf::detect_from;
    #[cfg(feature = "setup")]
    pub use crate::setup::{hosts::replace_block, netd_serves};
    #[cfg(feature = "serve")]
    pub use crate::trust_store::{link_domains, nrpt_rules, sha256_lines};
    #[cfg(feature = "serve")]
    pub use crate::upstream::{resolv_conf_servers, scutil_servers};
    pub use crate::wire::{answer, cap_ttl};
}

/// Whether an address is this machine talking to itself: loopback, or on a Mac one of the zone's translated addresses
/// (routed to this machine's own interface and nowhere else). The front door binds the wildcard, so it is reachable
/// from the network the machine is on, and the services behind it are development fixtures with no authentication:
/// only this machine is answered.
pub fn on_this_machine(ip: std::net::IpAddr) -> bool {
    let net = Net::native();
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || (net.virtual_ && net.offset(v4).is_some()),
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}
