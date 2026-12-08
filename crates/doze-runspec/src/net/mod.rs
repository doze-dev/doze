//! Container networking, decided on the host and handed to the guest agent as data.
//!
//! Nothing here touches a kernel. The engine keeps a [`NetState`] (networks, attachments, bound ports) and moves
//! it with pure steps: [`NetState::create_network`] (IPAM: Moby's default pools, subnet and gateway checks),
//! [`NetState::connect`] (addresses, Ethernet address, interface name), [`publish`] (host ports). From the state
//! it derives, per container, a [`NetPlan`] the agent carries out blindly: interfaces, routes, sysctls, the
//! `/etc` files and the [`DnsView`] its DNS server answers from; and for the whole machine a [`Policy`], the
//! firewall intent, with [`allowed`] as the reference any rule set is tested against.
//!
//! For the agent's DNS server there is [`answer`], which decides one question, and a wire codec
//! ([`parse_query`], [`build_response`]) so that the server is a socket loop and no more.
//!
//! The behaviour follows a real Docker engine, scenario by scenario: `tests/oracle/net-golden` holds the
//! recordings and `tests/net_oracle.rs` the comparison. `NOTES.md`, "Networking", has what the recordings showed.

mod cidr;
mod firewall;
mod ipam;
mod model;
mod names;
mod plan;
mod publish;
mod routes;
mod state;
mod wire;

pub use cidr::Cidr;
pub use firewall::{
    Named, NetworkPolicy, Origin, Packet, Policy, Transport, Verdict, allowed, policy,
};
pub use ipam::{IpamState, NetworkRequest, Pool, allocate_address, create_network, default_pools};
pub use model::{
    Driver, Endpoint, Link, Mac, Network, OPT_BRIDGE_NAME, OPT_DEFAULT_BRIDGE, OPT_ICC,
    OPT_MASQUERADE, OPT_MTU, Subnet,
};
pub use names::{
    Answer, DnsView, EMBEDDED_DNS, NameRecord, Question, TTL, Zone, answer, dns_view, ranked,
};
pub use plan::{Interface, Namespace, NetInputs, NetPlan, Route, net_plan};
pub use publish::{EPHEMERAL, PortCursor, Published, publish};
pub use routes::{Collision, parse_route_table, route_collisions};
pub use state::{ConnectRequest, NetState};
pub use wire::{
    MAX_TCP, MAX_UDP, Malformed, Query, Rcode, Record, RecordData, build_response, encode_query,
    error_response, from_arpa, parse_query, reply_for, to_arpa,
};
