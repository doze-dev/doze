use doze_order::Keyed;
use std::collections::BTreeMap;
use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::cidr::Cidr;
use crate::Error;

/// The option that names a network's bridge device.
pub const OPT_BRIDGE_NAME: &str = "com.docker.network.bridge.name";
/// The option that sets a network's MTU.
pub const OPT_MTU: &str = "com.docker.network.driver.mtu";
/// The option that turns traffic between containers of one network off (`false`).
pub const OPT_ICC: &str = "com.docker.network.bridge.enable_icc";
/// The option that turns outbound masquerading off (`false`).
pub const OPT_MASQUERADE: &str = "com.docker.network.bridge.enable_ip_masquerade";
/// The option that marks the default bridge.
pub const OPT_DEFAULT_BRIDGE: &str = "com.docker.network.bridge.default_bridge";

/// What kind of network it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Driver {
    /// A bridge in the VM with a veth per container.
    #[default]
    Bridge,
    /// The engine host's own network namespace.
    Host,
    /// No network but loopback.
    Null,
}

/// One address range of a network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subnet {
    /// The subnet, with no host bits set.
    pub subnet: Cidr,
    /// The gateway: the bridge's own address in the subnet.
    pub gateway: IpAddr,
    /// The part of the subnet that addresses are handed out from; `None` is all of it.
    #[serde(default)]
    pub ip_range: Option<Cidr>,
    /// Addresses that are never handed out, by the name the user gave each.
    #[serde(default)]
    pub aux_addresses: BTreeMap<String, IpAddr>,
}

/// A network containers attach to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Network {
    /// Its name.
    pub name: String,
    /// Its id (64 hex digits in Docker).
    pub id: String,
    /// What kind it is.
    #[serde(default)]
    pub driver: Driver,
    /// Its IPv4 range. A bridge network has exactly one.
    #[serde(default)]
    pub ipv4: Option<Subnet>,
    /// Its IPv6 range, when IPv6 is enabled.
    #[serde(default)]
    pub ipv6: Option<Subnet>,
    /// Whether containers on it are cut off from everything outside it.
    #[serde(default)]
    pub internal: bool,
    /// Whether it has IPv6.
    #[serde(default)]
    pub enable_ipv6: bool,
    /// Whether standalone containers may attach (a Swarm notion, kept for the API).
    #[serde(default)]
    pub attachable: bool,
    /// Labels.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Driver options, as given (`com.docker.network.bridge.name` and the like).
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

impl Network {
    /// The default `bridge` network as a fresh Docker engine has it: 172.17.0.0/16, gateway 172.17.0.1, on
    /// `docker0`.
    #[must_use]
    pub fn default_bridge() -> Self {
        let options = [
            (OPT_DEFAULT_BRIDGE, "true"),
            (OPT_ICC, "true"),
            (OPT_MASQUERADE, "true"),
            ("com.docker.network.bridge.host_binding_ipv4", "0.0.0.0"),
            (OPT_BRIDGE_NAME, "docker0"),
            (OPT_MTU, "1500"),
        ];
        Self {
            name: "bridge".to_owned(),
            id: "bridge".to_owned(),
            ipv4: "172.17.0.0/16".parse().ok().map(|subnet| Subnet {
                subnet,
                gateway: IpAddr::from([172, 17, 0, 1]),
                ip_range: None,
                aux_addresses: BTreeMap::new(),
            }),
            options: options
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .keyed(),
            ..Self::default()
        }
    }

    fn flag(&self, option: &str) -> bool {
        self.options
            .get(option)
            .is_none_or(|value| value != "false")
    }

    /// Whether this is the default bridge, where names do not resolve and legacy links work.
    #[must_use]
    pub fn is_default_bridge(&self) -> bool {
        self.options
            .get(OPT_DEFAULT_BRIDGE)
            .is_some_and(|value| value == "true")
    }

    /// The MTU of its interfaces: the option, or 1500.
    #[must_use]
    pub fn mtu(&self) -> u32 {
        self.options
            .get(OPT_MTU)
            .and_then(|value| value.parse().ok())
            .filter(|mtu| *mtu > 0)
            .unwrap_or(1500)
    }

    /// The name of its bridge device: the option, or `br-` and the first 12 characters of the id.
    #[must_use]
    pub fn bridge_name(&self) -> String {
        match self.options.get(OPT_BRIDGE_NAME) {
            Some(name) if !name.is_empty() => name.clone(),
            _ => format!("br-{}", self.id.chars().take(12).collect::<String>()),
        }
    }

    /// Whether containers on it may talk to each other (on unless the option says `false`).
    #[must_use]
    pub fn inter_container(&self) -> bool {
        self.flag(OPT_ICC)
    }

    /// Whether traffic leaving it for the outside is masqueraded as the host (on unless the option says `false`
    /// or the network is internal).
    #[must_use]
    pub fn masquerade(&self) -> bool {
        self.flag(OPT_MASQUERADE) && !self.internal
    }

    /// Both ranges, IPv4 first.
    pub fn subnets(&self) -> impl Iterator<Item = &Subnet> {
        self.ipv4.iter().chain(self.ipv6.iter())
    }
}

/// An Ethernet address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Mac(pub [u8; 6]);

impl Mac {
    /// A locally administered, unicast address from six bytes of the caller's randomness, as Moby 28 and later
    /// make them: the bytes with the "locally administered" bit set and the "group" bit cleared.
    #[must_use]
    pub fn from_random(mut bytes: [u8; 6]) -> Self {
        bytes[0] = (bytes[0] | 0x02) & 0xfe;
        Self(bytes)
    }

    /// The address older Docker engines (before 28) derived from a container's IPv4 address: `02:42` and the four
    /// bytes of the address, so 172.17.0.2 gave `02:42:ac:11:00:02`.
    #[must_use]
    pub fn from_ipv4(address: std::net::Ipv4Addr) -> Self {
        let [a, b, c, d] = address.octets();
        Self([0x02, 0x42, a, b, c, d])
    }

    /// Whether it is locally administered and unicast, as a generated address must be.
    #[must_use]
    pub fn is_local_unicast(&self) -> bool {
        self.0[0] & 0x03 == 0x02
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

impl FromStr for Mac {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let bad = || {
            Error::invalid(format!(
                "{} is not a valid mac address",
                crate::signal::clip(text)
            ))
        };
        let mut bytes = [0u8; 6];
        let mut parts = text.split([':', '-']);
        for slot in &mut bytes {
            let part = parts.next().filter(|p| p.len() == 2).ok_or_else(bad)?;
            *slot = u8::from_str_radix(part, 16).map_err(|_| bad())?;
        }
        if parts.next().is_some() {
            return Err(bad());
        }
        Ok(Self(bytes))
    }
}

impl TryFrom<String> for Mac {
    type Error = Error;

    fn try_from(text: String) -> Result<Self, Error> {
        text.parse()
    }
}

impl From<Mac> for String {
    fn from(mac: Mac) -> Self {
        mac.to_string()
    }
}

/// A legacy `--link`: another container, and the name it is known by here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The name of the container linked to.
    pub target: String,
    /// The alias; the target's own name when `--link name` gave none.
    pub alias: String,
}

impl Link {
    /// Reads `name` or `name:alias`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let (target, alias) = text.split_once(':').unwrap_or((text, text));
        Self {
            target: target.trim_start_matches('/').to_owned(),
            alias: alias.to_owned(),
        }
    }
}

/// One container's attachment to one network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    /// The container's id.
    pub container: String,
    /// The container's name.
    pub container_name: String,
    /// The container's host name as given with `-h`; empty when it was left to default to the short id.
    #[serde(default)]
    pub hostname: String,
    /// The network's name.
    pub network: String,
    /// Its IPv4 address there.
    #[serde(default)]
    pub ipv4: Option<IpAddr>,
    /// Its IPv6 address there.
    #[serde(default)]
    pub ipv6: Option<IpAddr>,
    /// Its Ethernet address there.
    pub mac: Mac,
    /// Extra names it answers to on this network (`--network-alias`, Compose service names).
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Legacy links declared on this attachment.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Which network provides the container's default route: the highest wins (`--gw-priority`).
    #[serde(default)]
    pub gw_priority: i64,
    /// The interface's name inside the container (`eth0`). It is given when the container joins, the lowest
    /// number that is free, and never changes while the attachment lasts.
    pub interface: String,
    /// The order of joining among all attachments, which is the order of the container's lines in `/etc/hosts`.
    #[serde(default)]
    pub joined: u64,
}

impl Endpoint {
    /// Both addresses, IPv4 first.
    pub fn addresses(&self) -> impl Iterator<Item = IpAddr> + '_ {
        self.ipv4.iter().chain(self.ipv6.iter()).copied()
    }
}
