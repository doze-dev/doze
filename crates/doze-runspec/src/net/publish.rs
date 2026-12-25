use doze_order::Order;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};

use super::names::ranked;
use super::state::NetState;
use crate::Error;
use crate::ports::{HostPort, PortMapping, Protocol};

/// The host ports Docker picks from when `-p 80` names none: Linux's `ip_local_port_range` default.
pub const EPHEMERAL: (u16, u16) = (32_768, 60_999);

/// One bound host socket and where its traffic goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// The container that owns it.
    pub container: String,
    /// The address listened on (`0.0.0.0` and `::` are separate entries).
    pub host_ip: IpAddr,
    /// The port listened on.
    pub host_port: u16,
    /// TCP, UDP or SCTP.
    pub protocol: Protocol,
    /// The container's address the traffic is sent to.
    pub container_ip: IpAddr,
    /// The container's port.
    pub container_port: u16,
}

/// Where the last automatically chosen port of each protocol was. The next one is the one after it: Docker walks
/// the range and does not go back to a port that has been freed until it has come round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PortCursor {
    /// The last TCP port handed out.
    pub tcp: Option<u16>,
    /// The last UDP port handed out.
    pub udp: Option<u16>,
    /// The last SCTP port handed out.
    pub sctp: Option<u16>,
}

impl PortCursor {
    fn slot(&mut self, protocol: Protocol) -> &mut Option<u16> {
        match protocol {
            Protocol::Tcp => &mut self.tcp,
            Protocol::Udp => &mut self.udp,
            Protocol::Sctp => &mut self.sctp,
        }
    }
}

/// Two listening addresses of one family clash if they are the same or either is "any".
fn clash(a: IpAddr, b: IpAddr) -> bool {
    a.is_ipv4() == b.is_ipv4() && (a == b || a.is_unspecified() || b.is_unspecified())
}

/// The addresses a binding listens on: the one given, or both "any" addresses when none was.
fn listen_addresses(host_ip: Option<IpAddr>) -> Vec<IpAddr> {
    match host_ip {
        Some(ip) => vec![ip],
        None => vec![
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        ],
    }
}

fn taken(state: &NetState, protocol: Protocol, port: u16, on: &[IpAddr]) -> Option<IpAddr> {
    let same = state
        .published
        .iter()
        .filter(|p| p.protocol == protocol && p.host_port == port);
    same.map(|p| p.host_ip)
        .find(|held| on.iter().any(|ip| clash(*ip, *held)))
}

/// The next free port after the cursor, walking the range once round.
fn next_free(
    state: &NetState,
    cursor: Option<u16>,
    mapping: &PortMapping,
    range: (u16, u16),
) -> Option<u16> {
    let (low, high) = range;
    let on = listen_addresses(mapping.host_ip);
    let start = cursor
        .filter(|c| (low..high).contains(c))
        .map_or(low, |c| c + 1);
    let candidates = (start..=high).chain(low..start);
    candidates
        .into_iter()
        .find(|port| taken(state, mapping.protocol, *port, &on).is_none())
}

/// Binds a container's published ports, as Docker does when the container starts.
///
/// A fixed host port must be free on every address it listens on. A host range gives its first free port. No
/// host port gives the next port of `ephemeral` after the cursor of that protocol, in the order of the container
/// ports. With no host address a port is bound on `0.0.0.0` and on `::`, with one number. Traffic goes to the
/// container's address on the network that gives it its default route. A container with no such network (only
/// internal networks, the host's or another container's namespace, none) publishes nothing and that is no error.
///
/// # Errors
/// `Bind for <ip>:<port> failed: port is already allocated`, naming the address of the binding in the way, or
/// `all ports are allocated` for a range with nothing free; behind Docker's
/// `driver failed programming external connectivity on endpoint <name> (<id>):`. Nothing is bound if any fails.
pub fn publish(
    state: &mut NetState,
    cursor: &mut PortCursor,
    container: &str,
    mappings: &[PortMapping],
    ephemeral: (u16, u16),
) -> Result<Vec<Published>, Error> {
    let before = (state.published.len(), *cursor);
    let outcome = bind_all(state, cursor, container, mappings, ephemeral);
    if outcome.is_err() {
        state.published.truncate(before.0);
        *cursor = before.1;
    }
    outcome.map(|()| state.published.get(before.0..).unwrap_or_default().to_vec())
}

fn bind_all(
    state: &mut NetState,
    cursor: &mut PortCursor,
    container: &str,
    mappings: &[PortMapping],
    ephemeral: (u16, u16),
) -> Result<(), Error> {
    let target = ranked(state, container).into_iter().find(|e| {
        state
            .network(&e.network)
            .is_some_and(|n| !n.internal && (n.ipv4.is_some() || n.ipv6.is_some()))
    });
    let Some(endpoint) = target.cloned() else {
        return Ok(());
    };
    let failed = |why: String| {
        Error::invalid(format!(
            "failed to set up container networking: driver failed programming external connectivity on endpoint \
             {} ({}): {why}",
            endpoint.container_name, endpoint.container
        ))
    };
    let mut ordered: Vec<&PortMapping> = mappings.iter().collect();
    ordered.order_by_key(|m| (m.container_port, m.protocol));
    for mapping in ordered {
        let on = listen_addresses(mapping.host_ip);
        let host_port = match mapping.host_port {
            HostPort::Fixed(port) => match taken(state, mapping.protocol, port, &on) {
                Some(held) => {
                    return Err(failed(format!(
                        "Bind for {held}:{port} failed: port is already allocated"
                    )));
                }
                None => port,
            },
            HostPort::Range(low, high) => next_free(state, None, mapping, (low, high))
                .ok_or_else(|| failed("all ports are allocated".to_owned()))?,
            HostPort::Any => {
                let slot = cursor.slot(mapping.protocol);
                let port = next_free(state, *slot, mapping, ephemeral)
                    .ok_or_else(|| failed("all ports are allocated".to_owned()))?;
                *slot = Some(port);
                port
            }
        };
        for host_ip in on {
            // A listener on an IPv6 address reaches a container that has no IPv6 through its IPv4 address.
            let same_family = if host_ip.is_ipv4() {
                endpoint.ipv4
            } else {
                endpoint.ipv6
            };
            let Some(container_ip) = same_family.or(endpoint.ipv4).or(endpoint.ipv6) else {
                continue;
            };
            state.published.push(Published {
                container: container.to_owned(),
                host_ip,
                host_port,
                protocol: mapping.protocol,
                container_ip,
                container_port: mapping.container_port,
            });
        }
    }
    Ok(())
}
