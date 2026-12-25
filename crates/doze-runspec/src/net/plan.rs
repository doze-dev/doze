use doze_order::Order;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::cidr::Cidr;
use super::model::{Endpoint, Mac};
use super::names::{DnsView, EMBEDDED_DNS, dns_view, ranked};
use super::publish::Published;
use super::state::NetState;
use crate::Error;
use crate::files::{DnsOverrides, HostsInputs, hosts_file, parse_resolv_conf, resolv_conf_file};
use crate::request::NetworkMode;

/// Whose network namespace the container runs in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Namespace {
    /// Its own, with loopback and the interfaces of the plan (none, for `--network none`).
    #[default]
    Private,
    /// The engine host's own.
    Host,
    /// Another container's, by id or name: nothing is created, and the `/etc` files are that container's.
    Container(String),
}

/// One interface to create in the container: one end of a veth pair whose other end joins the network's bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interface {
    /// Its name inside the container (`eth0`).
    pub name: String,
    /// The network it attaches to.
    pub network: String,
    /// The bridge device in the VM that the other end joins.
    pub bridge: String,
    /// Its Ethernet address.
    pub mac: Mac,
    /// Its MTU.
    pub mtu: u32,
    /// Its addresses, each with the prefix length of its subnet. The kernel adds the on-link routes.
    pub addresses: Vec<Cidr>,
}

/// One route to add in the container, beyond the on-link ones the addresses bring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    /// Where to; `None` is the default route.
    pub destination: Option<Cidr>,
    /// The next hop.
    pub gateway: IpAddr,
    /// The interface it leaves by.
    pub interface: String,
}

/// Everything about one container's networking, decided: the agent creates what it says and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NetPlan {
    /// Whose namespace.
    pub namespace: Namespace,
    /// The interfaces, in the order of their names.
    #[serde(default)]
    pub interfaces: Vec<Interface>,
    /// The default routes: at most one for IPv4 and one for IPv6.
    #[serde(default)]
    pub routes: Vec<Route>,
    /// Kernel settings Docker makes in a container's own network namespace.
    #[serde(default)]
    pub sysctls: BTreeMap<String, String>,
    /// `/etc/hosts`, or `None` when the file is not this container's to write (the host's, or another container's).
    #[serde(default)]
    pub hosts: Option<String>,
    /// `/etc/resolv.conf`, or `None` likewise.
    #[serde(default)]
    pub resolv_conf: Option<String>,
    /// What the DNS server at 127.0.0.11 answers for this container; `None` when the container has no such
    /// server (default bridge only, host, none).
    #[serde(default)]
    pub dns: Option<DnsView>,
    /// The host ports bound for this container and where each one's traffic goes.
    #[serde(default)]
    pub published: Vec<Published>,
}

/// What a network plan is made from.
#[derive(Debug, Clone, Copy)]
pub struct NetInputs<'a> {
    /// The whole network state, with this container already connected to its networks.
    pub state: &'a NetState,
    /// The container's id.
    pub container: &'a str,
    /// The network mode it was created with.
    pub mode: &'a NetworkMode,
    /// Its host name (the short id when none was given), as in [`crate::ProcessSpec::hostname`].
    pub hostname: &'a str,
    /// Its domain name; may be empty.
    pub domainname: &'a str,
    /// `--add-host` values.
    pub extra_hosts: &'a [String],
    /// `--dns`, `--dns-search`, `--dns-opt`.
    pub dns: DnsOverrides<'a>,
    /// The contents of the engine host's `resolv.conf`.
    pub host_resolv_conf: &'a [u8],
    /// What `host-gateway` stands for.
    pub host_gateway: &'a [IpAddr],
}

/// The names of the container on its own lines of `/etc/hosts`: the host name, and before it the full name when
/// there is a domain or the host name has dots.
fn own_names(hostname: &str, domainname: &str) -> String {
    let full = if domainname.is_empty() {
        hostname.to_owned()
    } else {
        format!("{hostname}.{domainname}")
    };
    match full.split_once('.') {
        Some((short, _)) => format!("{full} {short}"),
        None => full,
    }
}

fn hosts(inputs: &NetInputs<'_>, own: &[&Endpoint]) -> Result<String, Error> {
    let base = hosts_file(HostsInputs {
        hostname: inputs.hostname,
        domainname: inputs.domainname,
        addresses: &[],
        extra_hosts: inputs.extra_hosts,
        host_gateway: inputs.host_gateway,
        desktop_names: false,
        ipv6: true,
    })?;
    let mut out = String::from_utf8_lossy(&base).into_owned();
    // Legacy links: on the default bridge they are lines of this file, the linked container's address under the
    // alias, its short id and its name.
    for endpoint in own {
        let on_default = inputs
            .state
            .network(&endpoint.network)
            .is_some_and(|n| n.is_default_bridge());
        for link in endpoint.links.iter().filter(|_| on_default) {
            let peers = inputs
                .state
                .endpoints
                .iter()
                .filter(|e| e.network == endpoint.network);
            if let Some(target) = peers.into_iter().find(|e| e.container_name == link.target) {
                let short: String = target.container.chars().take(12).collect();
                let mut names = vec![link.alias.clone(), short];
                if link.alias != target.container_name {
                    names.push(target.container_name.clone());
                }
                for address in target.addresses() {
                    let _ = writeln!(out, "{address}\t{}", names.join(" "));
                }
            }
        }
    }
    let names = own_names(inputs.hostname, inputs.domainname);
    for address in own.iter().flat_map(|e| e.addresses()) {
        let _ = writeln!(out, "{address}\t{names}");
    }
    Ok(out)
}

/// The resolv.conf of a container that has the embedded DNS server: the server's address, the search list, and
/// the options with `ndots:0` unless the user or the host set an `ndots`.
fn embedded_resolv_conf(inputs: &NetInputs<'_>) -> String {
    let host = parse_resolv_conf(inputs.host_resolv_conf);
    let search = if inputs.dns.search.is_empty() {
        host.search
    } else {
        inputs.dns.search.to_vec()
    };
    let mut options = if inputs.dns.options.is_empty() {
        host.options
    } else {
        inputs.dns.options.to_vec()
    };
    if !options.iter().any(|o| o.starts_with("ndots:")) {
        options.push("ndots:0".to_owned());
    }
    let mut out = format!("nameserver {EMBEDDED_DNS}\n");
    if !search.is_empty() && search.join(" ").trim() != "." {
        let _ = writeln!(out, "search {}", search.join(" "));
    }
    let _ = writeln!(out, "options {}", options.join(" "));
    out
}

fn interfaces(state: &NetState, own: &[&Endpoint]) -> Vec<Interface> {
    let mut list: Vec<Interface> = own
        .iter()
        .filter_map(|endpoint| {
            let network = state.network(&endpoint.network)?;
            let prefixed = |address: Option<IpAddr>, subnet: Option<&super::model::Subnet>| {
                Cidr::new(address?, subnet?.subnet.prefix())
            };
            let v4 = prefixed(endpoint.ipv4, network.ipv4.as_ref());
            let v6 = prefixed(endpoint.ipv6, network.ipv6.as_ref());
            Some(Interface {
                name: endpoint.interface.clone(),
                network: network.name.clone(),
                bridge: network.bridge_name(),
                mac: endpoint.mac,
                mtu: network.mtu(),
                addresses: v4.into_iter().chain(v6).collect(),
            })
        })
        .collect();
    list.order_by(|a, b| {
        a.name
            .len()
            .cmp(&b.name.len())
            .then_with(|| a.name.cmp(&b.name))
    });
    list
}

/// The default routes: for each family, through the gateway of the first network in rank order that has one.
/// An internal network has none to give.
fn routes(state: &NetState, container: &str) -> Vec<Route> {
    let rank = ranked(state, container);
    let through = |v4: bool| {
        rank.iter().find_map(|endpoint| {
            let network = state.network(&endpoint.network).filter(|n| !n.internal)?;
            let subnet = if v4 {
                network.ipv4.as_ref()
            } else {
                network.ipv6.as_ref()
            }?;
            let attached = if v4 { endpoint.ipv4 } else { endpoint.ipv6 };
            attached.map(|_| Route {
                destination: None,
                gateway: subnet.gateway,
                interface: endpoint.interface.clone(),
            })
        })
    };
    through(true).into_iter().chain(through(false)).collect()
}

fn sysctls(list: &[Interface]) -> BTreeMap<String, String> {
    // Any user may bind low ports and send pings inside a container's own namespace.
    let mut settings = BTreeMap::from([
        (
            "net.ipv4.ip_unprivileged_port_start".to_owned(),
            "0".to_owned(),
        ),
        (
            "net.ipv4.ping_group_range".to_owned(),
            "0 2147483647".to_owned(),
        ),
    ]);
    for interface in list
        .iter()
        .filter(|i| !i.addresses.iter().any(|a| !a.is_ipv4()))
    {
        settings.insert(
            format!("net.ipv6.conf.{}.disable_ipv6", interface.name),
            "1".to_owned(),
        );
    }
    settings
}

/// Plans one container's networking from the state it has been connected in.
///
/// Interfaces are named in the order the container joined its networks. The default route goes through the
/// network with the highest gateway priority, and among equals the one whose name sorts first. A container on
/// any user-defined network gets the embedded DNS server; on the default bridge alone it gets the host's
/// resolvers and no names but its `/etc/hosts`.
///
/// # Errors
/// A bad `--add-host` or `--dns` value, in Docker's wording.
pub fn net_plan(inputs: NetInputs<'_>) -> Result<NetPlan, Error> {
    match inputs.mode {
        NetworkMode::Host => {
            return Ok(NetPlan {
                namespace: Namespace::Host,
                ..NetPlan::default()
            });
        }
        NetworkMode::Container(other) => {
            return Ok(NetPlan {
                namespace: Namespace::Container(other.clone()),
                ..NetPlan::default()
            });
        }
        NetworkMode::None | NetworkMode::Bridge | NetworkMode::Named(_) => {}
    }
    let state = inputs.state;
    let own = state.endpoints_of(inputs.container);
    let list = interfaces(state, &own);
    let embedded = own.iter().any(|e| {
        state
            .network(&e.network)
            .is_some_and(|n| !n.is_default_bridge())
    });
    let host = parse_resolv_conf(inputs.host_resolv_conf);
    let servers = |list: &[String]| {
        list.iter()
            .filter_map(|s| s.split('%').next()?.parse().ok())
            .collect::<Vec<_>>()
    };
    let resolv_conf = if embedded {
        embedded_resolv_conf(&inputs)
    } else {
        String::from_utf8_lossy(&resolv_conf_file(
            inputs.host_resolv_conf,
            inputs.dns,
            false,
        )?)
        .into_owned()
    };
    Ok(NetPlan {
        namespace: Namespace::Private,
        routes: routes(state, inputs.container),
        sysctls: sysctls(&list),
        hosts: Some(hosts(&inputs, &own)?),
        resolv_conf: Some(resolv_conf),
        dns: embedded.then(|| {
            dns_view(
                state,
                inputs.container,
                &servers(inputs.dns.servers),
                &servers(&host.nameservers),
            )
        }),
        published: state
            .published
            .iter()
            .filter(|p| p.container == inputs.container)
            .cloned()
            .collect(),
        interfaces: list,
    })
}
