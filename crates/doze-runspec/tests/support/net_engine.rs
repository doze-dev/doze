//! A small engine over the network model, for the hand-written tests.

use std::net::IpAddr;

use doze_runspec::net::{
    Cidr, ConnectRequest, IpamState, NetInputs, NetPlan, NetState, NetworkRequest, PortCursor,
    default_pools, net_plan, parse_route_table,
};
use doze_runspec::{DnsOverrides, NetworkMode};

pub(crate) fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

pub(crate) fn cidr(text: &str) -> Cidr {
    text.parse().unwrap()
}

pub(crate) struct Engine {
    pub(crate) state: NetState,
    pub(crate) cursor: PortCursor,
    pub(crate) routes: Vec<Cidr>,
}

impl Engine {
    pub(crate) fn new() -> Self {
        Self {
            state: NetState::new(),
            cursor: PortCursor::default(),
            routes: parse_route_table(
                "default via 192.168.5.2 dev eth0\n192.168.5.0/24 dev eth0 scope link\n",
            ),
        }
    }

    pub(crate) fn network(
        &mut self,
        name: &str,
        edit: impl FnOnce(&mut NetworkRequest),
    ) -> Result<String, String> {
        let mut request = NetworkRequest {
            name: name.to_owned(),
            id: format!("{name}-id"),
            ..NetworkRequest::default()
        };
        edit(&mut request);
        let pools = default_pools();
        let ipam = IpamState {
            networks: &[],
            host_routes: &self.routes,
            pools: &pools,
            ipv6_pool: Some(cidr("fd12:3456:789a::/48")),
        };
        let made = self
            .state
            .create_network(&request, ipam)
            .map_err(|e| e.to_string())?;
        Ok(made
            .subnets()
            .map(|s| format!("{} via {}", s.subnet, s.gateway))
            .collect::<Vec<_>>()
            .join(", "))
    }

    pub(crate) fn join(
        &mut self,
        container: &str,
        network: &str,
        edit: impl FnOnce(&mut ConnectRequest),
    ) -> Result<String, String> {
        let mut request = ConnectRequest {
            container: format!("{container}00000000000000000000"),
            container_name: container.to_owned(),
            network: network.to_owned(),
            random: [0xab, 1, 2, 3, 4, 5],
            ..ConnectRequest::default()
        };
        edit(&mut request);
        let made = self.state.connect(&request).map_err(|e| e.to_string())?;
        Ok(made
            .addresses()
            .map(|a| a.to_string())
            .collect::<Vec<_>>()
            .join(" "))
    }

    pub(crate) fn plan(&self, container: &str, mode: &NetworkMode) -> NetPlan {
        net_plan(NetInputs {
            state: &self.state,
            container: &format!("{container}00000000000000000000"),
            mode,
            hostname: container,
            domainname: "",
            extra_hosts: &[],
            dns: DnsOverrides::default(),
            host_resolv_conf: b"nameserver 127.0.0.53\nsearch lan\n",
            host_gateway: &[],
        })
        .unwrap()
    }
}
