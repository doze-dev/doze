//! The guest protocol's network types: a network to make, a network held, the VM's own interface. They are
//! part of [`crate::guest`] and are named from there.

use doze_runspec::net::Cidr;
use serde::{Deserialize, Serialize};

/// A network to make: one bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkSpec {
    /// The network's name, as plans call it.
    pub name: String,
    /// The bridge device's name (at most 15 bytes).
    pub bridge: String,
    /// The bridge's own addresses, each with its subnet's prefix: the gateways. An internal network's bridge
    /// has them too (the VM reaches its containers); its containers get no route through them.
    #[serde(default)]
    pub addresses: Vec<Cidr>,
    /// The MTU.
    #[serde(default = "mtu")]
    pub mtu: u32,
    /// Whether its containers may talk to each other. When not, every container's port on the bridge is
    /// isolated: it reaches the bridge and nothing else.
    #[serde(default = "yes")]
    pub inter_container: bool,
}

fn mtu() -> u32 {
    1500
}

fn yes() -> bool {
    true
}

/// A network the agent holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkListing {
    /// What it was made from.
    #[serde(flatten)]
    pub spec: NetworkSpec,
    /// The interfaces on it: (container, the interface's name inside it).
    #[serde(default)]
    pub endpoints: Vec<(String, String)>,
}

/// The VM's own interface.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UplinkInfo {
    /// The interface's name; empty when the VM has no network device.
    #[serde(default)]
    pub interface: String,
    /// Its address and prefix, once DHCP has answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<Cidr>,
    /// The router.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router: Option<std::net::IpAddr>,
    /// The resolvers DHCP named: where containers' questions go when a plan names none.
    #[serde(default)]
    pub resolvers: Vec<std::net::IpAddr>,
    /// How long the first lease took to get, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took_ms: Option<u64>,
    /// Why there is no address, if the client gave up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}
