use doze_order::{Distinct, Keyed};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::cidr::Cidr;
use super::model::{Driver, Network, Subnet};
use crate::Error;

/// A range that networks without a subnet of their own are cut from, in slices of `size` bits of prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pool {
    /// The whole range.
    pub base: Cidr,
    /// The prefix length of each network cut from it.
    pub size: u8,
}

/// Moby's default IPv4 pools, in the order they are used: 172.17.0.0/16 to 172.31.0.0/16 as /16 networks, then
/// 192.168.0.0/16 in /20 slices. The default bridge takes the first slice of the first.
#[must_use]
pub fn default_pools() -> Vec<Pool> {
    let pool = |text: &str, size| text.parse().ok().map(|base| Pool { base, size });
    [
        pool("172.17.0.0/16", 16),
        pool("172.18.0.0/15", 16),
        pool("172.20.0.0/14", 16),
        pool("172.24.0.0/14", 16),
        pool("172.28.0.0/14", 16),
        pool("192.168.0.0/16", 20),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What `docker network create` was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkRequest {
    /// The name.
    pub name: String,
    /// The id the engine chose for it.
    pub id: String,
    /// The driver.
    pub driver: Driver,
    /// `--subnet` values, IPv4 and IPv6 mixed.
    pub subnets: Vec<String>,
    /// `--gateway` values; each belongs to the subnet that contains it.
    pub gateways: Vec<String>,
    /// `--ip-range` values; each belongs to the subnet that contains it.
    pub ip_ranges: Vec<String>,
    /// `--aux-address name=ip` values.
    pub aux_addresses: BTreeMap<String, String>,
    /// `--internal`
    pub internal: bool,
    /// `--ipv6`
    pub enable_ipv6: bool,
    /// `--attachable`
    pub attachable: bool,
    /// `--label` values.
    pub labels: BTreeMap<String, String>,
    /// `-o` values.
    pub options: BTreeMap<String, String>,
}

/// What exists already, which decides what a new network may be and gets.
#[derive(Debug, Clone, Copy)]
pub struct IpamState<'a> {
    /// Every network there is, the default bridge included.
    pub networks: &'a [Network],
    /// The destinations in the routing table of the machine the bridges live on (the VM), bridges' own left out.
    /// Pools that overlap one are skipped.
    pub host_routes: &'a [Cidr],
    /// The pools to cut IPv4 networks from.
    pub pools: &'a [Pool],
    /// The /48 that IPv6 networks without a subnet of their own are cut from in /64s (Docker derives a ULA prefix
    /// from the host's id); `None` if the engine has none.
    pub ipv6_pool: Option<Cidr>,
}

fn parse_subnet(text: &str) -> Result<Cidr, Error> {
    if !text.contains('/') {
        return Err(Error::invalid(format!(
            "netip.ParsePrefix({text:?}): no '/'"
        )));
    }
    let cidr: Cidr = text
        .parse()
        .map_err(|_| Error::invalid(format!("netip.ParsePrefix({text:?}): invalid prefix")))?;
    if cidr.network() != cidr {
        return Err(Error::invalid(format!(
            "invalid network config:\ninvalid subnet {cidr}: it should be {}",
            cidr.network()
        )));
    }
    Ok(cidr)
}

fn parse_address(text: &str) -> Result<IpAddr, Error> {
    text.parse()
        .map_err(|_| Error::invalid(format!("invalid IP address: {}", crate::signal::clip(text))))
}

/// The addresses of a subnet that no container may have: its first, its last if it is IPv4, its gateway and its
/// auxiliary addresses.
fn reserved(subnet: &Subnet) -> BTreeSet<IpAddr> {
    let mut taken: BTreeSet<IpAddr> = subnet.aux_addresses.values().copied().distinct();
    taken.insert(subnet.gateway);
    taken.extend(edges(&subnet.subnet));
    taken
}

fn edges(subnet: &Cidr) -> Vec<IpAddr> {
    match (subnet.size() > 2, subnet.is_ipv4()) {
        (true, true) => vec![subnet.first(), subnet.last()],
        (true, false) => vec![subnet.first()],
        _ => Vec::new(),
    }
}

/// The lowest address of `range` that is not in `taken`. The search is at most as long as `taken`.
fn lowest_free(range: &Cidr, taken: &BTreeSet<IpAddr>) -> Option<IpAddr> {
    let tries = u128::try_from(taken.len())
        .unwrap_or(u128::MAX)
        .saturating_add(1);
    (0..=tries.min(range.size().saturating_sub(1)))
        .filter_map(|offset| range.nth(offset))
        .find(|a| !taken.contains(a))
}

/// Hands out an address on a subnet as Moby does: the one asked for if it is free, otherwise the lowest free one
/// of the IP range (or of the subnet). The first address, the last (IPv4), the gateway, the auxiliary addresses
/// and those `in_use` are never handed out; an address is free again as soon as it leaves `in_use`.
///
/// # Errors
/// `Address already in use` for an address asked for that is taken or reserved, and
/// `no available IPv4 addresses on this network's address pools: <name> (<id>)` when the range is full; both
/// behind Docker's `failed to set up container networking:`.
pub fn allocate_address(
    network: &Network,
    subnet: &Subnet,
    in_use: &BTreeSet<IpAddr>,
    requested: Option<IpAddr>,
) -> Result<IpAddr, Error> {
    let mut taken = reserved(subnet);
    taken.extend(in_use.iter().copied());
    let failed =
        |why: String| Error::invalid(format!("failed to set up container networking: {why}"));
    if let Some(address) = requested {
        return if taken.contains(&address) || !subnet.subnet.contains(address) {
            Err(failed("Address already in use".to_owned()))
        } else {
            Ok(address)
        };
    }
    let range = subnet.ip_range.unwrap_or(subnet.subnet);
    let family = if subnet.subnet.is_ipv4() {
        "IPv4"
    } else {
        "IPv6"
    };
    lowest_free(&range, &taken).ok_or_else(|| {
        failed(format!(
            "no available {family} addresses on this network's address pools: {} ({})",
            network.name, network.id
        ))
    })
}

/// The first slice of the pools that overlaps no existing network and no route of the host.
fn from_pools(state: &IpamState<'_>) -> Result<Cidr, Error> {
    let used: Vec<Cidr> = state
        .networks
        .iter()
        .flat_map(Network::subnets)
        .map(|s| s.subnet)
        .collect();
    let routes = state.host_routes.iter().filter(|route| route.prefix() > 0);
    let blocked: Vec<Cidr> = used.iter().chain(routes).copied().collect();
    for pool in state.pools {
        let free = (0u128..).map_while(|index| pool.base.slice(pool.size, index));
        if let Some(found) = free
            .into_iter()
            .find(|slice| !blocked.iter().any(|b| b.overlaps(slice)))
        {
            return Ok(found);
        }
    }
    Err(Error::invalid(
        "all predefined address pools have been fully subnetted",
    ))
}

/// The next free /64 of the IPv6 pool.
fn from_ipv6_pool(state: &IpamState<'_>) -> Result<Cidr, Error> {
    let none = || Error::invalid("all predefined address pools have been fully subnetted");
    let pool = state.ipv6_pool.ok_or_else(none)?;
    let used: Vec<Cidr> = state
        .networks
        .iter()
        .filter_map(|n| n.ipv6.as_ref())
        .map(|s| s.subnet)
        .collect();
    let slices = (0u128..65_536).map_while(|index| pool.slice(64, index));
    slices
        .into_iter()
        .find(|slice| !used.iter().any(|u| u.overlaps(slice)))
        .ok_or_else(none)
}

/// The gateway, IP range and auxiliary addresses the request gives for `subnet`, with the gateway defaulting to
/// the lowest address that can be handed out.
fn furnish(subnet: Cidr, request: &Parsed) -> Subnet {
    let ip_range = request
        .ranges
        .iter()
        .copied()
        .find(|range| subnet.covers(range));
    let aux_addresses: BTreeMap<String, IpAddr> = request
        .aux
        .iter()
        .filter(|(_, a)| subnet.contains(*a))
        .map(|(n, a)| (n.clone(), *a))
        .keyed();
    let given = request
        .gateways
        .iter()
        .copied()
        .find(|g| subnet.contains(*g));
    let taken: BTreeSet<IpAddr> = edges(&subnet)
        .into_iter()
        .chain(aux_addresses.values().copied())
        .distinct();
    let fallback =
        lowest_free(&ip_range.unwrap_or(subnet), &taken).unwrap_or_else(|| subnet.first());
    Subnet {
        subnet,
        gateway: given.unwrap_or(fallback),
        ip_range,
        aux_addresses,
    }
}

struct Parsed {
    subnets: Vec<Cidr>,
    gateways: Vec<IpAddr>,
    ranges: Vec<Cidr>,
    aux: Vec<(String, IpAddr)>,
}

fn parse(request: &NetworkRequest) -> Result<Parsed, Error> {
    let parsed = Parsed {
        subnets: request
            .subnets
            .iter()
            .map(|s| parse_subnet(s))
            .collect::<Result<_, _>>()?,
        gateways: request
            .gateways
            .iter()
            .map(|g| parse_address(g))
            .collect::<Result<_, _>>()?,
        ranges: request
            .ip_ranges
            .iter()
            .map(|r| parse_subnet(r))
            .collect::<Result<_, _>>()?,
        aux: request
            .aux_addresses
            .iter()
            .map(|(name, a)| parse_address(a).map(|a| (name.clone(), a)))
            .collect::<Result<_, _>>()?,
    };
    let extras = !parsed.gateways.is_empty() || !parsed.ranges.is_empty() || !parsed.aux.is_empty();
    if parsed.subnets.is_empty() && extras {
        return Err(Error::invalid(
            "every ip-range or gateway must have a corresponding subnet",
        ));
    }
    let inside = |address: IpAddr| parsed.subnets.iter().any(|s| s.contains(address));
    if let Some(gateway) = parsed.gateways.iter().find(|g| !inside(**g)) {
        return Err(Error::invalid(format!(
            "no matching subnet for gateway {gateway}"
        )));
    }
    if let Some(range) = parsed
        .ranges
        .iter()
        .find(|r| !parsed.subnets.iter().any(|s| s.covers(r)))
    {
        return Err(Error::invalid(format!(
            "no matching subnet for range {range}"
        )));
    }
    if let Some((_, address)) = parsed.aux.iter().find(|(_, a)| !inside(*a)) {
        return Err(Error::invalid(format!(
            "no matching subnet for aux-address {address}"
        )));
    }
    Ok(parsed)
}

/// Makes a network as `docker network create` does: checks the request against what exists, takes the subnets
/// given or cuts one from the pools (the lowest slice that overlaps no network and no host route), and fills in
/// the gateway.
///
/// A subnet GIVEN by the user that overlaps a route of the host is accepted, as Docker accepts it; ask
/// [`route_collisions`](super::routes::route_collisions) afterwards and tell the user.
///
/// # Errors
/// A name that exists, a subnet that does not parse or has host bits set, two subnets of one family, a gateway,
/// range or auxiliary address outside every subnet, a subnet that overlaps another network's
/// (`Pool overlaps with other one on this address space`), or no pool left; in Docker's wording.
pub fn create_network(request: &NetworkRequest, state: &IpamState<'_>) -> Result<Network, Error> {
    if state.networks.iter().any(|n| n.name == request.name) {
        return Err(Error::invalid(format!(
            "network with name {} already exists",
            request.name
        )));
    }
    let mut network = Network {
        name: request.name.clone(),
        id: request.id.clone(),
        driver: request.driver,
        internal: request.internal,
        enable_ipv6: request.enable_ipv6,
        attachable: request.attachable,
        labels: request.labels.clone(),
        options: request.options.clone(),
        ..Network::default()
    };
    if request.driver != Driver::Bridge {
        return Ok(network);
    }
    let parsed = parse(request)?;
    let family = |v4: bool| {
        parsed
            .subnets
            .iter()
            .copied()
            .filter(move |s| s.is_ipv4() == v4)
    };
    if family(true).count() > 1 || family(false).count() > 1 {
        return Err(Error::invalid(
            "bridge driver doesn't support multiple subnets",
        ));
    }
    let existing: Vec<Cidr> = state
        .networks
        .iter()
        .flat_map(Network::subnets)
        .map(|s| s.subnet)
        .collect();
    if parsed
        .subnets
        .iter()
        .any(|s| existing.iter().any(|e| e.overlaps(s)))
    {
        return Err(Error::invalid(
            "invalid pool request: Pool overlaps with other one on this address space",
        ));
    }
    let v4 = match family(true).next() {
        Some(given) => given,
        None => from_pools(state)?,
    };
    network.ipv4 = Some(furnish(v4, &parsed));
    let v6 = match (family(false).next(), request.enable_ipv6) {
        (Some(given), _) => Some(given),
        (None, true) => Some(from_ipv6_pool(state)?),
        (None, false) => None,
    };
    network.ipv6 = v6.map(|subnet| furnish(subnet, &parsed));
    Ok(network)
}
