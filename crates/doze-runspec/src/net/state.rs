use doze_order::Order;
use std::collections::BTreeSet;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::ipam::{IpamState, NetworkRequest, allocate_address, create_network};
use super::model::{Driver, Endpoint, Link, Mac, Network, Subnet};
use super::publish::Published;
use crate::Error;
use crate::request::{ContainerRequest, NetworkMode};

/// Every network, every attachment and every published port there is: the whole of the engine's network state,
/// as data. Each method is a pure step from one state to the next; nothing here touches a kernel.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NetState {
    /// The networks, the default bridge included.
    pub networks: Vec<Network>,
    /// One entry for each container on each network.
    pub endpoints: Vec<Endpoint>,
    /// The host ports that are bound.
    #[serde(default)]
    pub published: Vec<Published>,
}

/// A container joining a network (`docker run --network` or `docker network connect`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectRequest {
    /// The container's id.
    pub container: String,
    /// The container's name.
    pub container_name: String,
    /// The host name given with `-h`; empty if none was.
    pub hostname: String,
    /// The network, by name or id.
    pub network: String,
    /// `--ip`
    pub ipv4: Option<String>,
    /// `--ip6`
    pub ipv6: Option<String>,
    /// `--mac-address`
    pub mac: Option<String>,
    /// Six bytes of the caller's randomness, for the Ethernet address when none is given.
    pub random: [u8; 6],
    /// `--network-alias` values.
    pub aliases: Vec<String>,
    /// `--link` values.
    pub links: Vec<Link>,
    /// `--gw-priority`
    pub gw_priority: i64,
}

impl ConnectRequest {
    /// The attachments a container asks for when it starts, in the order to make them: the network its mode
    /// names (with its fixed addresses, aliases, links and Ethernet address), then any further networks, bare.
    /// A container in the host's, another container's or no network has none. `random` is six bytes of the
    /// caller's randomness for each attachment's Ethernet address; each attachment uses them with its own number
    /// added to the last byte.
    #[must_use]
    pub fn for_container(
        request: &ContainerRequest,
        container: &str,
        name: &str,
        random: [u8; 6],
    ) -> Vec<Self> {
        let first = match &request.network_mode {
            NetworkMode::Bridge => "bridge",
            NetworkMode::Named(network) => network.as_str(),
            NetworkMode::Host | NetworkMode::None | NetworkMode::Container(_) => return Vec::new(),
        };
        let bare = |network: &str, number: u8| {
            let [a, b, c, d, e, last] = random;
            Self {
                container: container.to_owned(),
                container_name: name.to_owned(),
                hostname: request.hostname.clone().unwrap_or_default(),
                network: network.to_owned(),
                random: [a, b, c, d, e, last.wrapping_add(number)],
                ..Self::default()
            }
        };
        let primary = Self {
            ipv4: request.ipv4_address.clone(),
            ipv6: request.ipv6_address.clone(),
            mac: request.mac_address.clone(),
            aliases: request.network_aliases.clone(),
            links: request.links.iter().map(|link| Link::parse(link)).collect(),
            ..bare(first, 0)
        };
        let extra = request
            .extra_networks
            .iter()
            .zip(1u8..)
            .map(|(network, number)| bare(network, number));
        std::iter::once(primary).chain(extra).collect()
    }
}

impl NetState {
    /// A fresh engine: the default bridge and nothing else.
    #[must_use]
    pub fn new() -> Self {
        Self {
            networks: vec![Network::default_bridge()],
            ..Self::default()
        }
    }

    /// The network of that name or id.
    #[must_use]
    pub fn network(&self, name: &str) -> Option<&Network> {
        self.networks
            .iter()
            .find(|n| n.name == name || n.id == name)
    }

    /// The attachments of one container, in the order it joined.
    #[must_use]
    pub fn endpoints_of(&self, container: &str) -> Vec<&Endpoint> {
        let mut own: Vec<&Endpoint> = self
            .endpoints
            .iter()
            .filter(|e| e.container == container)
            .collect();
        own.order_by_key(|e| e.joined);
        own
    }

    /// The addresses in use on a network.
    #[must_use]
    pub fn in_use(&self, network: &str) -> BTreeSet<IpAddr> {
        let on = self.endpoints.iter().filter(|e| e.network == network);
        on.flat_map(Endpoint::addresses).collect()
    }

    /// `docker network create`: see [`create_network`]. `ipam` carries the pools and host routes; its `networks`
    /// field is ignored in favour of this state's.
    ///
    /// # Errors
    /// Whatever [`create_network`] refuses.
    pub fn create_network(
        &mut self,
        request: &NetworkRequest,
        ipam: IpamState<'_>,
    ) -> Result<&Network, Error> {
        let network = create_network(
            request,
            &IpamState {
                networks: &self.networks,
                ..ipam
            },
        )?;
        self.networks.push(network);
        self.networks
            .last()
            .ok_or_else(|| Error::invalid("no network"))
    }

    /// `docker network rm`.
    ///
    /// # Errors
    /// No such network, or one that containers are still attached to.
    pub fn remove_network(&mut self, name: &str) -> Result<(), Error> {
        let Some(found) = self.network(name).map(|n| n.name.clone()) else {
            return Err(Error::invalid(format!("network {name} not found")));
        };
        if self.endpoints.iter().any(|e| e.network == found) {
            return Err(Error::invalid(format!(
                "error while removing network: network {found} has active endpoints"
            )));
        }
        self.networks.retain(|n| n.name != found);
        Ok(())
    }

    /// Attaches a container to a network: checks the request as Docker does, hands out its addresses (the ones
    /// asked for, or the lowest free), its Ethernet address and its interface name.
    ///
    /// # Errors
    /// No such network; an alias or a fixed address on the default bridge; a fixed address outside the network's
    /// subnets, in use or reserved; a full network; an Ethernet address that does not parse. In Docker's wording.
    pub fn connect(&mut self, request: &ConnectRequest) -> Result<&Endpoint, Error> {
        let Some(network) = self.network(&request.network).cloned() else {
            return Err(Error::invalid(format!(
                "failed to set up container networking: network {} not found",
                request.network
            )));
        };
        check(&network, request)?;
        let in_use = self.in_use(&network.name);
        let address =
            |subnet: &Option<Subnet>, asked: &Option<String>| -> Result<Option<IpAddr>, Error> {
                let asked = asked
                    .as_deref()
                    .map(|text| fixed_address(&network, text))
                    .transpose()?;
                subnet
                    .as_ref()
                    .map(|s| allocate_address(&network, s, &in_use, asked))
                    .transpose()
            };
        let (ipv4, ipv6) = (
            address(&network.ipv4, &request.ipv4)?,
            address(&network.ipv6, &request.ipv6)?,
        );
        let own = self.endpoints_of(&request.container);
        let number = (0u32..)
            .find(|n| !own.iter().any(|e| e.interface == format!("eth{n}")))
            .unwrap_or(0);
        let mac = match &request.mac {
            Some(text) => text.parse()?,
            None => Mac::from_random(request.random),
        };
        self.endpoints.push(Endpoint {
            container: request.container.clone(),
            container_name: request.container_name.clone(),
            hostname: request.hostname.clone(),
            network: network.name.clone(),
            ipv4,
            ipv6,
            mac,
            aliases: request.aliases.clone(),
            links: request.links.clone(),
            gw_priority: request.gw_priority,
            interface: format!("eth{number}"),
            joined: self
                .endpoints
                .iter()
                .map(|e| e.joined + 1)
                .max()
                .unwrap_or(0),
        });
        self.endpoints
            .last()
            .ok_or_else(|| Error::invalid("no endpoint"))
    }

    /// `docker network disconnect`: the container's addresses there are free again at once.
    pub fn disconnect(&mut self, container: &str, network: &str) {
        let name = self
            .network(network)
            .map_or(network, |n| n.name.as_str())
            .to_owned();
        self.endpoints
            .retain(|e| !(e.container == container && e.network == name));
    }

    /// A container is gone: its addresses and its published ports are free again.
    pub fn remove_container(&mut self, container: &str) {
        self.endpoints.retain(|e| e.container != container);
        self.published.retain(|p| p.container != container);
    }
}

fn check(network: &Network, request: &ConnectRequest) -> Result<(), Error> {
    if network.driver != Driver::Bridge || !network.is_default_bridge() {
        return Ok(());
    }
    if !request.aliases.is_empty() {
        return Err(Error::invalid(
            "network-scoped aliases are only supported for user-defined networks",
        ));
    }
    if request.ipv4.is_some() || request.ipv6.is_some() {
        return Err(Error::invalid(format!(
            "invalid config for network {}: invalid endpoint settings:\nuser-specified IP address is supported \
             on user-defined networks only",
            network.name
        )));
    }
    Ok(())
}

/// An address asked for with `--ip` or `--ip6`: it must parse and lie in one of the network's subnets.
fn fixed_address(network: &Network, text: &str) -> Result<IpAddr, Error> {
    let settings = |why: String| {
        Error::invalid(format!(
            "invalid config for network {}: invalid endpoint settings:\n{why}",
            network.name
        ))
    };
    let address: IpAddr = text
        .parse()
        .map_err(|_| settings(format!("invalid IP address {text}")))?;
    if network.subnets().any(|s| s.subnet.contains(address)) {
        Ok(address)
    } else {
        Err(settings(format!(
            "no configured subnet contains IP address {address}"
        )))
    }
}
