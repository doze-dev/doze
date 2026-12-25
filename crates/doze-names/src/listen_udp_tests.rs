//! UDP ports on a name (reachability note, "UDP, end to end", step 5): registered beside TCP's under a key of their
//! own, on the same translated-like network as `listen_tests.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::nat::Forwards;
use crate::pool::{LOOPBACK, Net};
use crate::ports::{parse_port_key, port_key, read_ports};
use crate::registry::tests::home;
use crate::table::read_port_table;
use crate::{Name, Registry};
use std::net::{Ipv4Addr, UdpSocket};

const TRANSLATED: Net = Net {
    a: 127,
    b: 0,
    virtual_: true,
};

fn reg(net: Net) -> Registry {
    let mut r = Registry::open(&home(), "doze");
    r.net = net;
    r
}

#[test]
fn keys_say_udp_and_an_older_reader_cannot_mistake_one() {
    assert_eq!(port_key(53, false), "53");
    assert_eq!(port_key(53, true), "53/udp");
    assert_eq!(parse_port_key("53"), Some((53, false)));
    assert_eq!(parse_port_key("8125/udp"), Some((8125, true)));
    assert_eq!(parse_port_key("53/sctp"), None);
    assert_eq!(parse_port_key("x/udp"), None);
    // What a netd from before UDP does with each key (table.rs: `parse::<u16>()`, skip what fails).
    assert!("8125/udp".parse::<u16>().is_err());
}

#[test]
fn where_an_address_is_local_listen_udp_binds_it_and_registers_nothing() {
    let r = reg(LOOPBACK);
    let lease = r
        .claim_at(&Name::qualified("dns", "shop"), Ipv4Addr::LOCALHOST)
        .unwrap();
    let ln = lease.listen_udp(0).unwrap();
    assert_eq!(ln.addr().ip(), lease.ip);
    assert!(r.snapshot()["dns.shop.doze"].ports.is_empty());
}

/// One port number, both protocols (a DNS server): two private ports, two keys, and each socket is its own.
#[test]
fn where_it_is_translated_tcp_and_udp_on_one_port_are_registered_apart() {
    let r = reg(TRANSLATED);
    let lease = r.claim(&Name::qualified("dns", "shop")).unwrap();
    let tcp = lease.listen(53).unwrap();
    let udp = lease.listen_udp(53).unwrap();
    assert_eq!(udp.addr().to_string(), format!("{}:53", lease.ip));
    let ports = r.snapshot()["dns.shop.doze"].ports.clone();
    let tcp_private = tcp.socket.local_addr().unwrap().port();
    let udp_private = udp.socket.local_addr().unwrap().port();
    assert_eq!(ports.get("53"), Some(&tcp_private));
    assert_eq!(ports.get("53/udp"), Some(&udp_private));
    assert_eq!(
        read_ports(r.path())["dns.shop.doze"].ports,
        ports,
        "the ports file says the same"
    );
    // The daemon's table finds each under its own protocol, and the address has UDP (its later fragments pass).
    let table = read_port_table(r.path(), TRANSLATED).unwrap();
    let v = lease.ip.octets();
    assert_eq!(table.private(v, 53), Some(tcp_private));
    assert_eq!(table.private_udp(v, 53), Some(udp_private));
    assert_eq!(table.public_udp(v, udp_private), Some(53));
    assert_eq!(table.public_udp(v, tcp_private), None);
    assert!(table.has_udp(v));
    // The private port is the socket: a datagram sent there arrives.
    let client = UdpSocket::bind((TRANSLATED.gateway(), 0)).unwrap();
    client
        .send_to(b"ask", (TRANSLATED.gateway(), udp_private))
        .unwrap();
    let mut buf = [0u8; 8];
    let (n, _) = udp.socket.recv_from(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"ask");
    // Dropping the UDP socket takes only its registration.
    drop(udp);
    let ports = r.snapshot()["dns.shop.doze"].ports.clone();
    assert!(!ports.contains_key("53/udp"), "{ports:?}");
    assert_eq!(ports.get("53"), Some(&tcp_private));
    drop(tcp);
    assert!(r.snapshot()["dns.shop.doze"].ports.is_empty());
}

#[test]
fn forward_udp_and_unforward_udp_leave_tcp_alone() {
    let r = reg(TRANSLATED);
    let lease = r.claim(&Name::qualified("sink", "shop")).unwrap();
    lease.forward(8125, 40001).unwrap();
    lease.forward_udp(8125, 40002).unwrap();
    lease.unforward_udp(8125).unwrap();
    let ports = r.snapshot()["sink.shop.doze"].ports.clone();
    assert_eq!(ports.len(), 1);
    assert_eq!(ports.get("8125"), Some(&40001));
    assert!(lease.forward_udp(0, 1).is_err(), "port 0 is not a port");
}
