//! Whatever is asked of it, the network model never hands an address out twice, never panics on bytes, and never
//! contradicts itself.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::net::IpAddr;

use doze_runspec::net::{
    Answer, Cidr, ConnectRequest, IpamState, MAX_UDP, NetInputs, NetState, NetworkRequest, Origin,
    Packet, PortCursor, Question, Rcode, Record, RecordData, Transport, Verdict, allowed, answer,
    build_response, default_pools, encode_query, from_arpa, net_plan, parse_query,
    parse_route_table, policy, publish, to_arpa,
};
use doze_runspec::{DnsOverrides, HostPort, NetworkMode, PortMapping, Protocol};
use proptest::prelude::*;

/// One thing an engine does to its network state.
#[derive(Debug, Clone)]
enum Step {
    Network {
        name: u8,
        subnet: Option<(u8, u8)>,
        internal: bool,
        v6: bool,
    },
    Join {
        container: u8,
        network: u8,
        fixed: Option<u8>,
        alias: bool,
    },
    Leave {
        container: u8,
        network: u8,
    },
    Remove {
        container: u8,
    },
    Publish {
        container: u8,
        port: Option<u16>,
    },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        2 => (0u8..5, prop::option::of((0u8..4, 24u8..31)), any::<bool>(), any::<bool>())
            .prop_map(|(name, subnet, internal, v6)| Step::Network { name, subnet, internal, v6 }),
        6 => (0u8..8, 0u8..6, prop::option::of(0u8..16), any::<bool>())
            .prop_map(|(container, network, fixed, alias)| Step::Join { container, network, fixed, alias }),
        2 => (0u8..8, 0u8..6).prop_map(|(container, network)| Step::Leave { container, network }),
        1 => (0u8..8).prop_map(|container| Step::Remove { container }),
        2 => (0u8..8, prop::option::of(8000u16..8004)).prop_map(|(container, port)| Step::Publish { container, port }),
    ]
}

fn network_name(n: u8) -> String {
    if n == 5 {
        "bridge".to_owned()
    } else {
        format!("net{n}")
    }
}

fn id(container: u8) -> String {
    format!("{container:02x}{}", "0".repeat(62))
}

fn make_network(
    state: &mut NetState,
    name: u8,
    subnet: Option<(u8, u8)>,
    internal: bool,
    v6: bool,
) {
    let routes = parse_route_table("default via 192.168.5.2 dev eth0\n192.168.5.0/24 dev eth0\n");
    let pools = default_pools();
    let request = NetworkRequest {
        name: network_name(name),
        id: format!("id{name}"),
        subnets: subnet
            .iter()
            .map(|(third, prefix)| format!("10.9.{third}.0/{prefix}"))
            .collect(),
        internal,
        enable_ipv6: v6,
        ..NetworkRequest::default()
    };
    let ipv6_pool = "fd00:1:2::/48".parse().ok();
    let ipam = IpamState {
        networks: &[],
        host_routes: &routes,
        pools: &pools,
        ipv6_pool,
    };
    let _ = state.create_network(&request, ipam);
}

fn join(state: &mut NetState, container: u8, network: u8, fixed: Option<u8>, alias: bool) {
    let base = state
        .network(&network_name(network))
        .and_then(|n| n.ipv4.as_ref())
        .map(|s| s.subnet);
    let request = ConnectRequest {
        container: id(container),
        container_name: format!("c{container}"),
        network: network_name(network),
        ipv4: fixed
            .and_then(|offset| base?.nth(u128::from(offset)))
            .map(|a| a.to_string()),
        random: [container, network, 3, 4, 5, 6],
        aliases: if alias && network != 5 {
            vec!["svc".to_owned()]
        } else {
            Vec::new()
        },
        ..ConnectRequest::default()
    };
    let there = |e: &doze_runspec::net::Endpoint| {
        e.container == request.container && e.network == request.network
    };
    if !state.endpoints.iter().any(there) {
        let _ = state.connect(&request);
    }
}

fn apply(state: &mut NetState, cursor: &mut PortCursor, step: &Step) {
    match step {
        Step::Network {
            name,
            subnet,
            internal,
            v6,
        } => make_network(state, *name, *subnet, *internal, *v6),
        Step::Join {
            container,
            network,
            fixed,
            alias,
        } => join(state, *container, *network, *fixed, *alias),
        Step::Leave { container, network } => {
            state.disconnect(&id(*container), &network_name(*network))
        }
        Step::Remove { container } => state.remove_container(&id(*container)),
        Step::Publish { container, port } => {
            let mapping = PortMapping {
                host_ip: None,
                host_port: port.map_or(HostPort::Any, HostPort::Fixed),
                container_port: 80,
                protocol: Protocol::Tcp,
            };
            let _ = publish(state, cursor, &id(*container), &[mapping], (32768, 32790));
        }
    }
}

fn run(steps: &[Step]) -> (NetState, PortCursor) {
    let (mut state, mut cursor) = (NetState::new(), PortCursor::default());
    for step in steps {
        apply(&mut state, &mut cursor, step);
    }
    (state, cursor)
}

fn check_addresses(state: &NetState) -> Result<(), TestCaseError> {
    for network in &state.networks {
        let mut seen = BTreeSet::new();
        for endpoint in state.endpoints.iter().filter(|e| e.network == network.name) {
            for address in endpoint.addresses() {
                prop_assert!(seen.insert(address), "{address} twice on {}", network.name);
                let subnet = network.subnets().find(|s| s.subnet.contains(address));
                let subnet = subnet.ok_or_else(|| {
                    TestCaseError::fail(format!("{address} outside {}", network.name))
                })?;
                prop_assert_ne!(address, subnet.gateway);
                prop_assert_ne!(address, subnet.subnet.first());
                if address.is_ipv4() {
                    prop_assert_ne!(address, subnet.subnet.last());
                }
            }
        }
    }
    let subnets: Vec<Cidr> = state
        .networks
        .iter()
        .flat_map(|n| n.subnets())
        .map(|s| s.subnet)
        .collect();
    for (at, one) in subnets.iter().enumerate() {
        prop_assert!(
            !subnets[at + 1..].iter().any(|other| other.overlaps(one)),
            "{one} overlaps another network"
        );
    }
    let mut bound = BTreeSet::new();
    for port in &state.published {
        prop_assert!(
            bound.insert((port.host_ip, port.host_port, port.protocol)),
            "{port:?} bound twice"
        );
    }
    Ok(())
}

proptest! {
    #[test]
    fn no_address_subnet_or_port_is_ever_given_twice(steps in prop::collection::vec(step(), 0..60)) {
        let (mut state, mut cursor) = (NetState::new(), PortCursor::default());
        for step in &steps {
            apply(&mut state, &mut cursor, step);
            check_addresses(&state)?;
            let names: BTreeSet<(String, String)> =
                state.endpoints.iter().map(|e| (e.container.clone(), e.interface.clone())).collect();
            prop_assert_eq!(names.len(), state.endpoints.len(), "an interface name twice in one container");
        }
    }

    #[test]
    fn a_released_address_is_the_next_one_given_if_it_is_the_lowest(count in 2usize..12, gone in 0usize..12) {
        let mut state = NetState::new();
        let join = |state: &mut NetState, n: usize| {
            let request = ConnectRequest { container: format!("c{n}"), container_name: format!("c{n}"), network: "bridge".into(), ..ConnectRequest::default() };
            state.connect(&request).unwrap().ipv4.unwrap()
        };
        let given: Vec<IpAddr> = (0..count).map(|n| join(&mut state, n)).collect();
        let gone = gone % count;
        state.remove_container(&format!("c{gone}"));
        prop_assert_eq!(join(&mut state, 99), given[gone]);
    }

    #[test]
    fn the_same_steps_give_the_same_state_and_plans(steps in prop::collection::vec(step(), 0..40)) {
        let (state, cursor) = run(&steps);
        let (again, cursor_again) = run(&steps);
        prop_assert_eq!(&state, &again);
        prop_assert_eq!(cursor, cursor_again);
        let json = serde_json::to_string(&state).unwrap();
        prop_assert_eq!(&serde_json::from_str::<NetState>(&json).unwrap(), &state);
        for container in 0u8..8 {
            let own = id(container);
            let inputs = |state| NetInputs {
                state,
                container: &own,
                mode: &NetworkMode::Bridge,
                hostname: "h",
                domainname: "",
                extra_hosts: &[],
                dns: DnsOverrides::default(),
                host_resolv_conf: b"nameserver 10.0.0.1\n",
                host_gateway: &[],
            };
            let plan = net_plan(inputs(&state)).unwrap();
            prop_assert_eq!(&plan, &net_plan(inputs(&again)).unwrap());
            let names: Vec<&str> = plan.interfaces.iter().map(|i| i.name.as_str()).collect();
            let mut sorted = names.clone();
            sorted.sort_by_key(|n| n[3..].parse::<u32>().unwrap());
            prop_assert_eq!(&names, &sorted);
            prop_assert!(plan.routes.iter().filter(|r| r.gateway.is_ipv4()).count() <= 1);
            for route in &plan.routes {
                prop_assert!(plan.interfaces.iter().any(|i| i.name == route.interface));
            }
            if let Some(view) = &plan.dns {
                // Every name a view holds resolves, and to addresses that some container on that network has.
                for zone in &view.zones {
                    for record in &zone.records {
                        let full = format!("{}.{}", record.name, zone.network);
                        let Answer::Addresses(list) = answer(view, &Question::A(full), 0) else {
                            continue;
                        };
                        prop_assert!(list.iter().all(|a| state.in_use(&zone.network).contains(a)));
                    }
                }
            }
        }
    }

    #[test]
    fn direct_traffic_between_containers_is_allowed_both_ways_or_neither(
        steps in prop::collection::vec(step(), 0..40),
        port in 1u16..,
    ) {
        let (state, _) = run(&steps);
        let rules = policy(&state, &["192.168.5.1".parse().unwrap()]);
        let addresses: Vec<IpAddr> = state.endpoints.iter().filter_map(|e| e.ipv4).collect();
        for a in &addresses {
            for b in &addresses {
                let go = |from: &IpAddr, to: &IpAddr, transport| {
                    let packet = Packet { from: Origin::Container(*from), to: *to, transport };
                    matches!(allowed(&rules, &packet), Verdict::ToContainer(..))
                };
                prop_assert_eq!(go(a, b, Transport::Icmp), go(b, a, Transport::Icmp), "{} and {}", a, b);
                let tcp = Transport::Port(Protocol::Tcp, port);
                prop_assert_eq!(go(a, b, tcp), go(b, a, tcp));
                // The outside never reaches a container by its own address.
                let outside = Packet { from: Origin::Outside, to: *b, transport: tcp };
                prop_assert_eq!(allowed(&rules, &outside), Verdict::Drop);
            }
        }
    }

    #[test]
    fn any_bytes_as_a_dns_packet(packet in prop::collection::vec(any::<u8>(), 0..600)) {
        if let Ok(query) = parse_query(&packet) {
            let _ = query.question();
            let records = vec![Record { ttl: 1, data: RecordData::Ptr(query.name.clone()) }; 40];
            let response = build_response(&query, Rcode::NoError, &records, MAX_UDP);
            prop_assert!(response.len() <= MAX_UDP.max(12 + packet.len()));
            prop_assert_eq!(&response[..2], &packet[..2]);
        }
    }

    #[test]
    fn a_question_survives_the_wire(
        id in any::<u16>(),
        labels in prop::collection::vec("[a-zA-Z0-9_-]{1,20}", 1..6),
        qtype in prop_oneof![Just(1u16), Just(28), Just(12), Just(15)],
    ) {
        let name = labels.join(".");
        let query = parse_query(&encode_query(id, &name, qtype)).unwrap();
        prop_assert_eq!((query.id, query.name.as_str(), query.qtype), (id, name.as_str(), qtype));
    }

    #[test]
    fn a_response_fits_or_says_it_was_cut(
        name in "[a-z]{1,30}(\\.[a-z]{1,30}){0,3}",
        targets in prop::collection::vec("[a-z]{1,40}(\\.[a-z]{1,40}){0,4}", 0..60),
        addresses in prop::collection::vec(any::<u32>(), 0..80),
        limit in 0usize..2000,
    ) {
        let query = parse_query(&encode_query(1, &name, 1)).unwrap();
        let mut records: Vec<Record> = addresses.iter().map(|a| Record { ttl: 9, data: RecordData::A((*a).into()) }).collect();
        records.extend(targets.iter().map(|t| Record { ttl: 9, data: RecordData::Ptr(t.clone()) }));
        let response = build_response(&query, Rcode::NoError, &records, limit);
        let floor = 12 + name.len() + 2 + 4;
        prop_assert!(response.len() <= limit.max(floor), "{} over {}", response.len(), limit);
        let written = usize::from(u16::from_be_bytes([response[6], response[7]]));
        let cut = response[2] & 0x02 != 0;
        prop_assert_eq!(cut, written < records.len());
        // The header and the question read back as the question that was asked.
        let mut as_query = response[..floor].to_vec();
        as_query[2] &= 0x7f;
        as_query[6] = 0;
        as_query[7] = 0;
        prop_assert_eq!(parse_query(&as_query).unwrap().name, name);
    }

    #[test]
    fn reverse_names_read_back(v4 in any::<u32>(), v6 in any::<u128>(), text in "\\PC{0,80}") {
        let four = IpAddr::from(std::net::Ipv4Addr::from(v4));
        let six = IpAddr::from(std::net::Ipv6Addr::from(v6));
        prop_assert_eq!(from_arpa(&to_arpa(four)), Some(four));
        prop_assert_eq!(from_arpa(&to_arpa(six)), Some(six));
        let _ = from_arpa(&text);
        let _ = text.parse::<Cidr>();
        let _ = parse_route_table(&text);
    }
}
