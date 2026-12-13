//! The network model by hand: pools, subnets, addresses and Ethernet addresses; then plans, names, published ports
//! and the reference firewall.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

#[path = "support/net_engine.rs"]
mod net_engine;

use doze_runspec::net::{
    Answer, Link, Mac, Namespace, NetworkRequest, Origin, Packet, Policy, Question, Transport,
    Verdict, allowed, answer, policy, publish, route_collisions,
};
use doze_runspec::{NetworkMode, Protocol, parse_port_spec};
use net_engine::{Engine, cidr, ip};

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

/// `web` on `zeta` and then `alpha`, and `db` on `alpha` under an alias.
fn two_networks() -> Engine {
    let mut engine = Engine::new();
    engine.network("zeta", |_| {}).unwrap();
    engine.network("alpha", |_| {}).unwrap();
    engine.join("web", "zeta", |_| {}).unwrap();
    engine.join("web", "alpha", |_| {}).unwrap();
    engine
        .join("db", "alpha", |r| r.aliases = vec!["Database".into()])
        .unwrap();
    engine
}

#[test]
fn a_container_on_two_networks() {
    let mut engine = two_networks();
    let plan = engine.plan("web", &NetworkMode::Named("zeta".into()));
    let shown: Vec<String> = plan
        .interfaces
        .iter()
        .map(|i| format!("{} {} {}", i.name, i.network, i.addresses[0]))
        .collect();
    // Named in the order of joining; the default route by the order of the networks' names.
    assert_eq!(
        shown,
        ["eth0 zeta 172.18.0.2/16", "eth1 alpha 172.19.0.2/16"]
    );
    let route = &plan.routes[0];
    assert_eq!(
        (plan.routes.len(), route.gateway, route.interface.as_str()),
        (1, ip("172.19.0.1"), "eth1")
    );
    assert_eq!(plan.interfaces[1].bridge, "br-alpha-id");
    let resolv = "nameserver 127.0.0.11\nsearch lan\noptions ndots:0\n";
    assert_eq!(plan.resolv_conf.as_deref(), Some(resolv));
    assert!(
        plan.hosts
            .as_deref()
            .unwrap()
            .ends_with("172.18.0.2\tweb\n172.19.0.2\tweb\n")
    );
    assert_eq!(plan.sysctls["net.ipv6.conf.eth1.disable_ipv6"], "1");
    engine.state.disconnect("web00000000000000000000", "zeta");
    engine.join("web", "bridge", |_| {}).unwrap();
    let again = engine.plan("web", &NetworkMode::Named("zeta".into()));
    // The freed interface name is used again; "alpha" sorts before "bridge", so it keeps the default route.
    let names: Vec<&str> = again.interfaces.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["eth0", "eth1"]);
    assert_eq!(again.interfaces[0].network, "bridge");
    assert_eq!(again.routes[0].gateway, ip("172.19.0.1"));
}

#[test]
fn names_on_two_networks() {
    let engine = two_networks();
    let view = engine
        .plan("web", &NetworkMode::Named("zeta".into()))
        .dns
        .unwrap();
    let zones: Vec<&str> = view.zones.iter().map(|z| z.network.as_str()).collect();
    assert_eq!(zones, ["alpha", "zeta"]);
    // The host's resolvers are asked from the host's side, so a loopback one stays in the list.
    assert_eq!(view.upstream, [ip("127.0.0.53")]);
    let ask = |q: Question| answer(&view, &q, 0);
    let db = Answer::Addresses(vec![ip("172.19.0.3")]);
    assert_eq!(ask(Question::A("database".into())), db);
    assert_eq!(ask(Question::A("DB.alpha.".into())), db);
    assert_eq!(
        ask(Question::A("web".into())),
        Answer::Addresses(vec![ip("172.19.0.2")])
    );
    assert_eq!(
        ask(Question::A("web.zeta".into())),
        Answer::Addresses(vec![ip("172.18.0.2")])
    );
    assert_eq!(ask(Question::Aaaa("db".into())), Answer::NoData);
    assert_eq!(
        ask(Question::Ptr(ip("172.19.0.3"))),
        Answer::Names(vec!["db.alpha".into()])
    );
    assert_eq!(ask(Question::A("example.com".into())), Answer::Forward);
    assert_eq!(ask(Question::Other("db".into())), Answer::Forward);
}

#[test]
fn the_default_bridge_has_no_names_but_links() {
    let mut engine = Engine::new();
    engine.join("db", "bridge", |_| {}).unwrap();
    engine
        .join("web", "bridge", |r| {
            r.links = vec![Link::parse("db:database"), Link::parse("db")]
        })
        .unwrap();
    let plan = engine.plan("web", &NetworkMode::Bridge);
    assert!(plan.dns.is_none());
    // No embedded server: the host's resolvers, less the loopback one, so Docker's public fallback.
    assert_eq!(
        plan.resolv_conf.as_deref(),
        Some("nameserver 8.8.8.8\nnameserver 8.8.4.4\nsearch lan\n")
    );
    let hosts = plan.hosts.unwrap();
    assert!(
        hosts.ends_with(
            "172.17.0.2\tdatabase db0000000000 db\n172.17.0.2\tdb db0000000000\n172.17.0.3\tweb\n"
        ),
        "{hosts}"
    );
    let none = engine.plan("nobody", &NetworkMode::None);
    assert_eq!(
        (none.namespace, none.interfaces.len(), none.routes.len()),
        (Namespace::Private, 0, 0)
    );
    assert_eq!(
        engine.plan("x", &NetworkMode::Host).namespace,
        Namespace::Host
    );
    assert_eq!(
        engine
            .plan("x", &NetworkMode::Container("db".into()))
            .namespace,
        Namespace::Container("db".into())
    );
    assert_eq!(engine.plan("x", &NetworkMode::Host).hosts, None);
}

#[test]
fn shared_aliases_internal_networks_and_private_links() {
    let mut engine = Engine::new();
    engine.network("inside", |r| r.internal = true).unwrap();
    for name in ["a", "b", "c"] {
        engine
            .join(name, "inside", |r| r.aliases = vec!["svc".into()])
            .unwrap();
    }
    engine
        .join("d", "inside", |r| r.links = vec![Link::parse("a:first")])
        .unwrap();
    let view = engine
        .plan("d", &NetworkMode::Named("inside".into()))
        .dns
        .unwrap();
    let turn = |n| match answer(&view, &Question::A("svc".into()), n) {
        Answer::Addresses(list) => list
            .iter()
            .map(|a| a.to_string())
            .collect::<Vec<_>>()
            .join(" "),
        other => panic!("{other:?}"),
    };
    assert_eq!(turn(0), "172.18.0.2 172.18.0.3 172.18.0.4");
    assert_eq!(turn(1), "172.18.0.3 172.18.0.4 172.18.0.2");
    assert_eq!(turn(5), "172.18.0.4 172.18.0.2 172.18.0.3");
    assert_eq!(
        answer(&view, &Question::A("first".into()), 0),
        Answer::Addresses(vec![ip("172.18.0.2")])
    );
    // Nothing leaves an internal network, questions included.
    assert_eq!(
        answer(&view, &Question::A("example.com".into()), 0),
        Answer::ServFail
    );
    assert_eq!(
        answer(&view, &Question::Ptr(ip("1.1.1.1")), 0),
        Answer::ServFail
    );
    let other = engine
        .plan("a", &NetworkMode::Named("inside".into()))
        .dns
        .unwrap();
    assert_eq!(
        answer(&other, &Question::A("first".into()), 0),
        Answer::ServFail
    );
    assert!(
        engine
            .plan("a", &NetworkMode::Named("inside".into()))
            .routes
            .is_empty()
    );
}

fn bind(engine: &mut Engine, container: &str, spec: &str) -> Result<Vec<String>, String> {
    let id = format!("{container}00000000000000000000");
    let mappings = parse_port_spec(spec).unwrap();
    let bound = publish(
        &mut engine.state,
        &mut engine.cursor,
        &id,
        &mappings,
        (32768, 60999),
    )
    .map_err(|e| e.to_string())?;
    Ok(bound
        .iter()
        .map(|p| {
            format!(
                "{}:{}->{}:{}",
                p.host_ip, p.host_port, p.container_ip, p.container_port
            )
        })
        .collect())
}

#[test]
fn published_ports() {
    let mut engine = Engine::new();
    engine.network("inside", |r| r.internal = true).unwrap();
    engine.join("a", "bridge", |_| {}).unwrap();
    engine.join("b", "bridge", |_| {}).unwrap();
    engine.join("c", "inside", |_| {}).unwrap();
    assert_eq!(
        bind(&mut engine, "a", "8080:80").unwrap(),
        ["0.0.0.0:8080->172.17.0.2:80", ":::8080->172.17.0.2:80"]
    );
    let clash = bind(&mut engine, "b", "127.0.0.1:8080:80").unwrap_err();
    assert!(clash.ends_with("endpoint b (b00000000000000000000): Bind for 0.0.0.0:8080 failed: port is already allocated"), "{clash}");
    assert_eq!(bind(&mut engine, "b", "8080:80/udp").unwrap().len(), 2);
    assert_eq!(
        bind(&mut engine, "b", "80").unwrap()[0],
        "0.0.0.0:32768->172.17.0.3:80"
    );
    assert_eq!(
        bind(&mut engine, "b", "81").unwrap()[0],
        "0.0.0.0:32769->172.17.0.3:81"
    );
    assert_eq!(
        bind(&mut engine, "b", "9000-9001:80").unwrap()[0],
        "0.0.0.0:9000->172.17.0.3:80"
    );
    assert_eq!(
        bind(&mut engine, "a", "9000-9001:80").unwrap()[0],
        "0.0.0.0:9001->172.17.0.2:80"
    );
    assert!(
        bind(&mut engine, "a", "9000-9001:80")
            .unwrap_err()
            .ends_with("all ports are allocated")
    );
    // Nothing is published from an internal network, and that is not an error.
    assert!(bind(&mut engine, "c", "8081:80").unwrap().is_empty());
    engine.state.remove_container("b00000000000000000000");
    // The counter does not go back for a port that was freed.
    assert_eq!(
        bind(&mut engine, "a", "80").unwrap()[0],
        "0.0.0.0:32770->172.17.0.2:80"
    );
    assert_eq!(
        bind(&mut engine, "a", "127.0.0.1:9000:80").unwrap(),
        ["127.0.0.1:9000->172.17.0.2:80"]
    );
}

/// Two ordinary networks, one with inter-container traffic off, one internal; `a` publishes 8080 everywhere and
/// `b` publishes 9090 on loopback only.
fn firewalled() -> Policy {
    let mut engine = Engine::new();
    engine.network("one", |_| {}).unwrap();
    engine.network("two", |_| {}).unwrap();
    let icc_off = (
        "com.docker.network.bridge.enable_icc".to_owned(),
        "false".to_owned(),
    );
    engine
        .network("quiet", |r| r.options = [icc_off].into())
        .unwrap();
    engine.network("inside", |r| r.internal = true).unwrap();
    let joins = [
        ("a", "one"),
        ("b", "one"),
        ("c", "two"),
        ("q1", "quiet"),
        ("q2", "quiet"),
        ("i", "inside"),
    ];
    for (container, network) in joins {
        engine.join(container, network, |_| {}).unwrap();
    }
    bind(&mut engine, "a", "8080:80").unwrap();
    bind(&mut engine, "b", "127.0.0.1:9090:80").unwrap();
    policy(&engine.state, &[ip("192.168.5.1")])
}

fn tcp(rules: &Policy, from: Origin, to: &str, port: u16) -> Verdict {
    let transport = Transport::Port(Protocol::Tcp, port);
    allowed(
        rules,
        &Packet {
            from,
            to: ip(to),
            transport,
        },
    )
}

#[test]
fn the_reference_firewall_between_containers() {
    let rules = firewalled();
    let from = |address: &str| Origin::Container(ip(address));
    let (a, c, q1, i) = (
        from("172.18.0.2"),
        from("172.19.0.2"),
        from("172.20.0.2"),
        from("172.21.0.2"),
    );
    assert_eq!(
        tcp(&rules, a, "172.18.0.3", 80),
        Verdict::ToContainer(ip("172.18.0.3"), 80)
    );
    assert_eq!(tcp(&rules, a, "172.19.0.2", 80), Verdict::Drop);
    assert_eq!(tcp(&rules, c, "172.18.0.2", 80), Verdict::Drop);
    assert_eq!(tcp(&rules, q1, "172.20.0.3", 80), Verdict::Drop);
    assert_eq!(
        tcp(&rules, q1, "172.20.0.2", 80),
        Verdict::ToContainer(ip("172.20.0.2"), 80)
    );
    assert_eq!(
        tcp(&rules, a, "1.1.1.1", 443),
        Verdict::ToOutside { masquerade: true }
    );
    assert_eq!(tcp(&rules, i, "1.1.1.1", 443), Verdict::Drop);
    assert_eq!(tcp(&rules, i, "192.168.5.1", 22), Verdict::Drop);
    assert_eq!(
        tcp(&rules, i, "172.21.0.2", 80),
        Verdict::ToContainer(ip("172.21.0.2"), 80)
    );
    let ping = Packet {
        from: a,
        to: ip("172.18.0.1"),
        transport: Transport::Icmp,
    };
    assert_eq!(allowed(&rules, &ping), Verdict::ToHost);
}

#[test]
fn the_reference_firewall_and_published_ports() {
    let rules = firewalled();
    let (a, c) = (
        Origin::Container(ip("172.18.0.2")),
        Origin::Container(ip("172.19.0.2")),
    );
    // A published port, by every road: another network's container through its own gateway, the host's address,
    // the host's loopback, and from outside.
    let to_a = Verdict::ToContainer(ip("172.18.0.2"), 80);
    assert_eq!(tcp(&rules, c, "172.19.0.1", 8080), to_a);
    assert_eq!(tcp(&rules, a, "192.168.5.1", 8080), to_a);
    assert_eq!(tcp(&rules, Origin::Host, "127.0.0.1", 8080), to_a);
    assert_eq!(tcp(&rules, Origin::Outside, "192.168.5.1", 8080), to_a);
    // One bound to loopback is the host's alone.
    assert_eq!(
        tcp(&rules, Origin::Outside, "192.168.5.1", 9090),
        Verdict::Drop
    );
    assert_eq!(tcp(&rules, c, "172.19.0.1", 9090), Verdict::ToHost);
    assert_eq!(
        tcp(&rules, Origin::Host, "127.0.0.1", 9090),
        Verdict::ToContainer(ip("172.18.0.3"), 80)
    );
    assert_eq!(
        tcp(&rules, Origin::Host, "172.21.0.2", 80),
        Verdict::ToContainer(ip("172.21.0.2"), 80)
    );
    assert_eq!(
        tcp(&rules, Origin::Outside, "172.18.0.2", 80),
        Verdict::Drop
    );
}

#[test]
fn the_run_plan_carries_the_network_plan() {
    use doze_runspec::net::ConnectRequest;
    use doze_runspec::{ContainerRequest, Facts, Host, RunPlan};
    let image = doze_oci::ImageConfig::parse(
        br#"{"architecture":"arm64","os":"linux","config":{"Cmd":["/bin/sh"]}}"#,
    )
    .unwrap();
    let request = ContainerRequest {
        network_mode: NetworkMode::Named("alpha".into()),
        extra_networks: vec!["zeta".into()],
        network_aliases: vec!["front".into()],
        ipv4_address: Some("172.19.0.9".into()),
        links: vec!["db:database".into()],
        ..ContainerRequest::default()
    };
    let mut engine = two_networks();
    let id = "new00000000000000000000";
    let joins = ConnectRequest::for_container(&request, id, "new", [9; 6]);
    let asked: Vec<(&str, Option<&str>, usize)> = joins
        .iter()
        .map(|j| (j.network.as_str(), j.ipv4.as_deref(), j.aliases.len()))
        .collect();
    assert_eq!(asked, [("alpha", Some("172.19.0.9"), 1), ("zeta", None, 0)]);
    assert_ne!(joins[0].random, joins[1].random);
    for join in &joins {
        engine.state.connect(join).unwrap();
    }
    let host = Host {
        container_id: id.into(),
        ..Host::default()
    };
    let plan = RunPlan::new(&image, &request, &host, Facts::default()).unwrap();
    assert!(plan.net.is_none());
    let before = plan.files.resolv_conf.clone();
    let plan = plan.with_net(engine.plan("new", &request.network_mode));
    let net = plan.net.as_ref().unwrap();
    assert_eq!(net.interfaces[0].addresses[0].to_string(), "172.19.0.9/16");
    // The files are the network plan's: it knows the addresses and the embedded DNS server.
    assert_ne!(plan.files.resolv_conf, before);
    assert!(
        plan.files
            .resolv_conf
            .starts_with("nameserver 127.0.0.11\n")
    );
    assert!(plan.files.hosts.contains("172.19.0.9\tnew\n"));
    let json = serde_json::to_string(&plan).unwrap();
    assert_eq!(serde_json::from_str::<RunPlan>(&json).unwrap(), plan);
    // A plan written before there was a network plan still reads.
    let old = json.replace(
        &format!(",\"net\":{}", serde_json::to_string(net).unwrap()),
        "",
    );
    assert!(serde_json::from_str::<RunPlan>(&old).unwrap().net.is_none());
    let none = ContainerRequest {
        network_mode: NetworkMode::Host,
        ..ContainerRequest::default()
    };
    assert!(ConnectRequest::for_container(&none, id, "new", [0; 6]).is_empty());
}
