use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::cidr::Cidr;
use super::model::Network;

/// A subnet of a network that is also a route of the host: traffic for the host's side of it would go to the
/// bridge instead. Docker allows it; the user should be told (the VPN and home-network case).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collision {
    /// The network's subnet.
    pub subnet: Cidr,
    /// The host route it overlaps.
    pub route: Cidr,
}

/// Which subnets of `network` overlap a route of the host. A route with prefix length 0 (a default route)
/// overlaps everything and is not counted.
#[must_use]
pub fn route_collisions(network: &Network, host_routes: &[Cidr]) -> Vec<Collision> {
    let real = host_routes.iter().filter(|route| route.prefix() > 0);
    real.flat_map(|route| {
        let hit = network.subnets().filter(|s| s.subnet.overlaps(route));
        hit.map(|s| Collision {
            subnet: s.subnet,
            route: *route,
        })
    })
    .collect()
}

/// The destinations of a Linux routing table as `ip route show` prints it, one route a line (`default` is
/// `0.0.0.0/0`, a bare address is a /32). Lines it cannot read are passed over.
#[must_use]
pub fn parse_route_table(text: &str) -> Vec<Cidr> {
    let destination = |line: &str| -> Option<Cidr> {
        let word = line.split_whitespace().next()?;
        match word {
            "default" => "0.0.0.0/0".parse().ok(),
            _ if word.contains('/') => word.parse().ok(),
            _ => word
                .parse::<IpAddr>()
                .ok()
                .and_then(|ip| Cidr::new(ip, if ip.is_ipv4() { 32 } else { 128 })),
        }
    };
    text.lines().filter_map(destination).collect()
}
