//! The network model by hand, part one: pools, subnets, addresses and Ethernet addresses.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

// Shared by two test files; each uses a part of it.
#[allow(dead_code)]
#[path = "support/net_engine.rs"]
mod net_engine;

use doze_runspec::net::{Mac, NetworkRequest, route_collisions};
use net_engine::{Engine, cidr};

#[test]
fn pools_are_used_lowest_first_and_skip_what_is_taken_or_routed() {
    let mut engine = Engine::new();
    let made: Vec<String> = (0..16)
        .map(|n| engine.network(&format!("n{n}"), |_| {}).unwrap())
        .collect();
    assert_eq!(made[0], "172.18.0.0/16 via 172.18.0.1");
    assert_eq!(made[13], "172.31.0.0/16 via 172.31.0.1");
    // 192.168.0.0/20 holds the host's own 192.168.5.0/24 and is passed over.
    assert_eq!(made[14], "192.168.16.0/20 via 192.168.16.1");
    engine.state.remove_network("n3").unwrap();
    engine.state.remove_network("n1").unwrap();
    assert_eq!(
        engine.network("again", |_| {}).unwrap(),
        "172.19.0.0/16 via 172.19.0.1"
    );
    // 14 slices of /16 and 15 of /20 in all: 15 are in use, so 14 more fit and then there is no pool left.
    let more = (0..40)
        .map(|n| engine.network(&format!("more{n}"), |_| {}))
        .take_while(Result::is_ok)
        .count();
    assert_eq!(more, 14);
    assert_eq!(
        engine.network("one-too-many", |_| {}).unwrap_err(),
        "all predefined address pools have been fully subnetted"
    );
}

#[test]
fn subnets_are_checked_as_docker_checks_them() {
    let mut engine = Engine::new();
    let mut refuse = |edit: &dyn Fn(&mut NetworkRequest)| engine.network("x", edit).unwrap_err();
    let with = |subnets: &'static [&'static str],
                gateways: &'static [&'static str],
                ranges: &'static [&'static str]| {
        move |r: &mut NetworkRequest| {
            r.subnets = subnets.iter().map(|s| (*s).to_owned()).collect();
            r.gateways = gateways.iter().map(|s| (*s).to_owned()).collect();
            r.ip_ranges = ranges.iter().map(|s| (*s).to_owned()).collect();
        }
    };
    assert_eq!(
        refuse(&with(&["banana"], &[], &[])),
        "netip.ParsePrefix(\"banana\"): no '/'"
    );
    assert_eq!(
        refuse(&with(&["10.77.0.9/24"], &[], &[])),
        "invalid network config:\ninvalid subnet 10.77.0.9/24: it should be 10.77.0.0/24"
    );
    assert_eq!(
        refuse(&with(&["10.1.0.0/24", "10.2.0.0/24"], &[], &[])),
        "bridge driver doesn't support multiple subnets"
    );
    assert_eq!(
        refuse(&with(&[], &["10.77.0.1"], &[])),
        "every ip-range or gateway must have a corresponding subnet"
    );
    assert_eq!(
        refuse(&with(&["10.77.0.0/24"], &["10.78.0.1"], &[])),
        "no matching subnet for gateway 10.78.0.1"
    );
    assert_eq!(
        refuse(&with(&["10.77.0.0/24"], &[], &["10.78.0.0/28"])),
        "no matching subnet for range 10.78.0.0/28"
    );
    assert_eq!(
        refuse(&with(&["172.17.128.0/24"], &[], &[])),
        "invalid pool request: Pool overlaps with other one on this address space"
    );
    engine.network("x", |_| {}).unwrap();
    assert_eq!(
        engine.network("x", |_| {}).unwrap_err(),
        "network with name x already exists"
    );
}

#[test]
fn gateways_ranges_and_the_host_route_warning() {
    let mut engine = Engine::new();
    let made = engine.network("ranged", |r| {
        r.subnets = vec!["10.77.0.0/16".into()];
        r.ip_ranges = vec!["10.77.5.0/24".into()];
    });
    // The gateway is the lowest address that can be handed out, which is the first of the range.
    assert_eq!(made.unwrap(), "10.77.0.0/16 via 10.77.5.0");
    assert_eq!(engine.join("a", "ranged", |_| {}).unwrap(), "10.77.5.1");
    assert_eq!(
        engine
            .join("b", "ranged", |r| r.ipv4 = Some("10.77.9.9".into()))
            .unwrap(),
        "10.77.9.9"
    );
    // Docker lets a network take the host's own subnet; the collision is there to be shown to the user.
    engine
        .network("clash", |r| r.subnets = vec!["192.168.5.0/24".into()])
        .unwrap();
    let clash = route_collisions(engine.state.network("clash").unwrap(), &engine.routes);
    assert_eq!((clash.len(), clash[0].route), (1, cidr("192.168.5.0/24")));
    assert!(route_collisions(engine.state.network("ranged").unwrap(), &engine.routes).is_empty());
    let six = engine.network("six", |r| r.enable_ipv6 = true).unwrap();
    assert_eq!(
        six,
        "172.18.0.0/16 via 172.18.0.1, fd12:3456:789a::/64 via fd12:3456:789a::1"
    );
    assert_eq!(
        engine.join("a", "six", |_| {}).unwrap(),
        "172.18.0.2 fd12:3456:789a::2"
    );
}

#[test]
fn addresses_are_the_lowest_free_and_come_back_at_once() {
    let mut engine = Engine::new();
    engine
        .network("small", |r| r.subnets = vec!["10.77.0.0/29".into()])
        .unwrap();
    let got: Vec<String> = ["a", "b", "c", "d", "e"]
        .iter()
        .map(|c| engine.join(c, "small", |_| {}).unwrap())
        .collect();
    assert_eq!(
        got,
        [
            "10.77.0.2",
            "10.77.0.3",
            "10.77.0.4",
            "10.77.0.5",
            "10.77.0.6"
        ]
    );
    assert_eq!(
        engine.join("f", "small", |_| {}).unwrap_err(),
        "failed to set up container networking: no available IPv4 addresses on this network's address pools: small (small-id)"
    );
    engine.state.remove_container("c00000000000000000000");
    engine.state.remove_container("a00000000000000000000");
    assert_eq!(engine.join("f", "small", |_| {}).unwrap(), "10.77.0.2");
    assert_eq!(engine.join("g", "small", |_| {}).unwrap(), "10.77.0.4");
    for taken in ["10.77.0.0", "10.77.0.1", "10.77.0.7", "10.77.0.3"] {
        let error = engine
            .join("h", "small", |r| r.ipv4 = Some(taken.into()))
            .unwrap_err();
        assert_eq!(
            error, "failed to set up container networking: Address already in use",
            "{taken}"
        );
    }
    assert_eq!(
        engine
            .join("h", "small", |r| r.ipv4 = Some("10.9.9.9".into()))
            .unwrap_err(),
        "invalid config for network small: invalid endpoint settings:\nno configured subnet contains IP address 10.9.9.9"
    );
    assert!(
        engine
            .join("h", "bridge", |r| r.aliases = vec!["x".into()])
            .unwrap_err()
            .contains("user-defined networks")
    );
    assert!(
        engine
            .join("h", "nowhere", |_| {})
            .unwrap_err()
            .ends_with("network nowhere not found")
    );
}

#[test]
fn ethernet_addresses() {
    assert_eq!(Mac::from_random([0xff; 6]).to_string(), "fe:ff:ff:ff:ff:ff");
    assert_eq!(
        Mac::from_random([0x01, 2, 3, 4, 5, 6]).to_string(),
        "02:02:03:04:05:06"
    );
    assert!(Mac::from_random([0x37, 0, 0, 0, 0, 0]).is_local_unicast());
    assert_eq!(
        Mac::from_ipv4("172.17.0.2".parse().unwrap()).to_string(),
        "02:42:ac:11:00:02"
    );
    assert_eq!(
        "02:42:AC:11:00:02".parse::<Mac>().unwrap(),
        Mac([2, 0x42, 0xac, 0x11, 0, 2])
    );
    for bad in [
        "",
        "02:42",
        "02:42:ac:11:00:02:03",
        "zz:42:ac:11:00:02",
        "0242ac110002",
    ] {
        assert_eq!(
            bad.parse::<Mac>().unwrap_err().to_string(),
            format!("{bad} is not a valid mac address")
        );
    }
}
