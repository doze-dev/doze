use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::cidr::Cidr;
use super::publish::Published;
use super::state::NetState;
use crate::ports::Protocol;

/// What the firewall needs to know of one network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkPolicy {
    /// The network's name.
    pub name: String,
    /// The bridge device it lives on.
    pub bridge: String,
    /// Its subnets.
    pub subnets: Vec<Cidr>,
    /// The bridge's own addresses in them; empty for an internal network, which has no way out.
    pub gateways: Vec<IpAddr>,
    /// Whether its containers are cut off from everything outside it.
    pub internal: bool,
    /// Whether its containers may talk to each other.
    pub inter_container: bool,
    /// Whether traffic leaving it for the outside is rewritten to come from the host.
    pub masquerade: bool,
}

/// What traffic is allowed, as data: the intent that nftables rules (or anything else) are written from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Policy {
    /// Every bridge network.
    pub networks: Vec<NetworkPolicy>,
    /// Every published port.
    pub published: Vec<Published>,
    /// The engine host's own addresses other than the bridges' (its uplink).
    pub host_addresses: Vec<IpAddr>,
    /// Containers whose every TCP port the engine may reach through the agent's dial port, published or not: those
    /// with a `.doze` name, which reaches the container's own ports (doze-containers, names for every container). No
    /// firewall rule comes of it: the dial port is the engine's alone. Empty from an engine that names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<Named>,
}

/// A container the engine reaches on any of its TCP ports ([`Policy::named`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// The container.
    pub container: String,
    /// Its address the dial port connects to.
    pub container_ip: IpAddr,
}

/// Where a packet starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A container, sending from this address of its own.
    Container(IpAddr),
    /// The engine host itself.
    Host,
    /// Anywhere else, arriving on the host's uplink.
    Outside,
}

/// What a packet carries, as far as the rules care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// TCP, UDP or SCTP to a port.
    Port(Protocol, u16),
    /// ICMP (a ping).
    Icmp,
}

/// The first packet of a flow. Replies to an allowed flow are always allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    /// Where it starts.
    pub from: Origin,
    /// The address it is sent to.
    pub to: IpAddr,
    /// What it carries.
    pub transport: Transport,
}

/// What becomes of a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Dropped.
    Drop,
    /// Delivered to a container, at this address and port (the port is the packet's own for direct traffic and
    /// the container's for a published port; 0 for ICMP).
    ToContainer(IpAddr, u16),
    /// Delivered to the engine host itself (a bridge address or the host's own): whether anything listens there
    /// is not the firewall's business.
    ToHost,
    /// Sent on to the outside world; `masquerade` says whether its source is rewritten to the host's, without
    /// which no reply finds its way back from beyond the host.
    ToOutside {
        /// Whether the source address is rewritten.
        masquerade: bool,
    },
}

/// The firewall intent of a whole network state.
#[must_use]
pub fn policy(state: &NetState, host_addresses: &[IpAddr]) -> Policy {
    let networks = state
        .networks
        .iter()
        .filter(|n| n.ipv4.is_some() || n.ipv6.is_some());
    Policy {
        networks: networks
            .map(|network| NetworkPolicy {
                name: network.name.clone(),
                bridge: network.bridge_name(),
                subnets: network.subnets().map(|s| s.subnet).collect(),
                gateways: if network.internal {
                    Vec::new()
                } else {
                    network.subnets().map(|s| s.gateway).collect()
                },
                internal: network.internal,
                inter_container: network.inter_container(),
                masquerade: network.masquerade(),
            })
            .collect(),
        published: state.published.clone(),
        host_addresses: host_addresses.to_vec(),
        named: Vec::new(),
    }
}

impl Policy {
    fn network_of(&self, address: IpAddr) -> Option<&NetworkPolicy> {
        self.networks
            .iter()
            .find(|n| n.subnets.iter().any(|s| s.contains(address)))
    }

    fn is_host(&self, address: IpAddr) -> bool {
        self.host_addresses.contains(&address)
            || self.networks.iter().any(|n| n.gateways.contains(&address))
    }

    /// The published port a packet to a host address hits, if any: same protocol and port, and listening on
    /// that address or on every address of its family.
    fn binding(&self, to: IpAddr, transport: Transport) -> Option<&Published> {
        let Transport::Port(protocol, port) = transport else {
            return None;
        };
        self.published.iter().find(|p| {
            let listens = p.host_ip == to
                || (p.host_ip.is_unspecified() && p.host_ip.is_ipv4() == to.is_ipv4());
            p.protocol == protocol && p.host_port == port && listens
        })
    }
}

/// The reference decision for one packet: what any implementation of the policy must do with it.
///
/// - Containers of one network reach each other unless the network has inter-container traffic off.
/// - A container does not reach a container of another network by its address, in either direction.
/// - A published port is reached at any host address it listens on (a bridge's gateway address counts), from
///   containers of any network, from the container itself, from the host and from outside; one bound to
///   loopback only from the host.
/// - A container reaches the host's addresses and the outside unless its network is internal.
/// - The host reaches every container directly. The outside reaches none directly.
#[must_use]
pub fn allowed(policy: &Policy, packet: &Packet) -> Verdict {
    let port = match packet.transport {
        Transport::Port(_, port) => port,
        Transport::Icmp => 0,
    };
    let published = |to: IpAddr| {
        policy
            .binding(to, packet.transport)
            .map(|p| Verdict::ToContainer(p.container_ip, p.container_port))
    };
    match packet.from {
        Origin::Host => {
            if packet.to.is_loopback() || policy.is_host(packet.to) {
                return published(packet.to).unwrap_or(Verdict::ToHost);
            }
            match policy.network_of(packet.to) {
                Some(_) => Verdict::ToContainer(packet.to, port),
                None => Verdict::ToOutside { masquerade: false },
            }
        }
        Origin::Outside => {
            let reachable = policy.host_addresses.contains(&packet.to);
            reachable.then(|| published(packet.to)).flatten().unwrap_or(
                match (reachable, packet.transport) {
                    (true, Transport::Icmp) => Verdict::ToHost,
                    _ => Verdict::Drop,
                },
            )
        }
        Origin::Container(source) => {
            let Some(home) = policy.network_of(source) else {
                return Verdict::Drop;
            };
            if policy.is_host(packet.to) {
                return if home.internal {
                    Verdict::Drop
                } else {
                    published(packet.to).unwrap_or(Verdict::ToHost)
                };
            }
            match policy.network_of(packet.to) {
                Some(there)
                    if there.name == home.name && (home.inter_container || source == packet.to) =>
                {
                    Verdict::ToContainer(packet.to, port)
                }
                Some(_) => Verdict::Drop,
                None if home.internal => Verdict::Drop,
                None => Verdict::ToOutside {
                    masquerade: home.masquerade,
                },
            }
        }
    }
}
