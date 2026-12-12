//! A listener's transport and hand-back (minor 5) across builds: a 2.4 module's listeners read in a 2.5 host as TCP
//! that hands nothing back, a 2.5 module's UDP listener reads in a 2.4 host with every older field intact (that host
//! serves it as TCP, which is why a module checks the agreed minor before it declares UDP), and the agreed minor says
//! which.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use doze_module_proto::msg;
use doze_module_proto::msg::instance::{Listener, Transport};
use doze_module_proto::version::{CURRENT, Version, negotiate};
use minicbor::{Decode, Encode};

/// A listener as a 2.4 build has it: every field up to `tcp`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct Listener24 {
    #[n(0)]
    name: String,
    #[n(1)]
    port: u16,
    #[n(2)]
    http: bool,
    #[n(3)]
    #[cbor(default)]
    routes: Vec<String>,
    #[n(4)]
    #[cbor(default)]
    tcp: bool,
}

fn across<A: Encode<()>, B: for<'b> Decode<'b, ()>>(a: &A) -> B {
    msg::decode(&msg::encode(a).unwrap()).unwrap()
}

#[test]
fn a_2_4_modules_listener_is_tcp_and_hands_nothing_back() {
    let old = Listener24 {
        name: "console".into(),
        port: 9093,
        http: true,
        routes: vec!["@".into()],
        tcp: true,
    };
    let read: Listener = across(&old);
    assert_eq!(read.transport, Transport::Tcp);
    assert!(!read.hands_back);
    assert_eq!(
        (read.name.as_str(), read.port, read.http, read.tcp),
        ("console", 9093, true, true)
    );
    assert_eq!(read.routes, ["@"]);
}

#[test]
fn a_2_5_modules_udp_listener_reads_in_a_2_4_host_with_the_rest_intact() {
    let new = Listener {
        name: "dns".into(),
        port: 53,
        transport: Transport::Both,
        hands_back: true,
        ..Listener::default()
    };
    let old: Listener24 = across(&new);
    assert_eq!((old.name.as_str(), old.port, old.http), ("dns", 53, false));
    let back: Listener = across(&new);
    assert_eq!(back, new, "a 2.5 host reads it whole");
}

#[test]
fn every_transport_survives_the_wire() {
    for t in [Transport::Tcp, Transport::Udp, Transport::Both] {
        let l = Listener {
            name: "main".into(),
            transport: t,
            ..Listener::default()
        };
        let back: Listener = across(&l);
        assert_eq!(back.transport, t);
    }
}

#[test]
fn a_module_may_declare_udp_only_under_minor_5() {
    assert_eq!(CURRENT, Version { major: 2, minor: 5 });
    let with_old_host = negotiate(CURRENT, Version { major: 2, minor: 4 }, false).unwrap();
    assert!(
        !with_old_host.has(5),
        "an older host serves every listener as TCP"
    );
    let with_new_host = negotiate(CURRENT, CURRENT, false).unwrap();
    assert!(with_new_host.has(5));
}
