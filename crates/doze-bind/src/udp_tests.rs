//! UDP listeners (module protocol minor 5, doze.hcl `protocol`): planned beside TCP on one port number, bound as a
//! UDP socket with names off and on, and registered under their own key where addresses are translated.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use crate::plan::tests::{decl, listener};
use crate::{Addressing, bind, plan};
use doze_module_proto::msg::instance::{Address, Listener, Transport};
use doze_names::Registry;
use doze_names::pool::TRANSLATED_LOOPBACK;
use std::net::UdpSocket;

fn on(name: &str, port: u16, transport: Transport) -> Listener {
    Listener {
        transport,
        ..listener(name, port, false, &[])
    }
}

fn home() -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let i = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("doze-bind-udp-{}-{i}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn tcp_backend(_: &str, _: &crate::ListenerPlan) -> Address {
    Address::Tcp("127.0.0.1:1".into())
}

/// A UDP port nobody holds on 127.0.0.1, whose TCP twin is free too.
fn free_both() -> u16 {
    loop {
        let u = UdpSocket::bind("127.0.0.1:0").unwrap();
        let p = u.local_addr().unwrap().port();
        if std::net::TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return p;
        }
    }
}

#[test]
fn one_port_number_carries_tcp_for_one_instance_and_udp_for_another_on_a_shared_address() {
    let dns = decl("dns", Some(53), 0, vec![on("main", 0, Transport::Udp)]);
    let web = decl("web", Some(53), 0, vec![on("main", 0, Transport::Tcp)]);
    let p = plan("shop", &[dns, web], Addressing::Shared).unwrap();
    assert_eq!(p.instances[0].listeners[0].transport, Transport::Udp);
    // Both on one address and port is still a clash, whichever protocol each carries.
    let a = decl("a", Some(53), 0, vec![on("main", 0, Transport::Both)]);
    let b = decl("b", Some(53), 0, vec![on("main", 0, Transport::Udp)]);
    let errs = plan("shop", &[a, b], Addressing::Off)
        .unwrap_err()
        .join("; ");
    assert!(errs.contains("both use port 53"), "{errs}");
}

#[test]
fn a_udp_port_has_no_url_and_its_address_is_host_and_port() {
    let d = decl("sink", Some(8125), 0, vec![on("main", 0, Transport::Udp)]);
    let p = plan("shop", &[d], Addressing::Own).unwrap();
    let i = &p.instances[0];
    assert_eq!(i.url(&i.listeners[0]), "");
    assert_eq!(i.addr(&i.listeners[0]), "sink.shop.doze:8125");
}

#[test]
fn names_off_both_binds_tcp_and_udp_on_the_same_loopback_port() {
    let port = free_both();
    let d = decl("dns", Some(port), 0, vec![on("main", 0, Transport::Both)]);
    let p = plan("shop", &[d], Addressing::Off).unwrap();
    let reg = Registry::open(&home(), "doze");
    let bound = bind(&p, &reg, &tcp_backend).unwrap();
    let main = &bound.instances["dns"].listeners["main"];
    let tcp = main.socket.as_ref().unwrap().local_addr().unwrap();
    let udp = main.udp.as_ref().unwrap().local_addr().unwrap();
    assert_eq!((tcp.port(), udp.port()), (port, port));
    assert_eq!(main.public, tcp);
    // What arrives at the public address is the socket's.
    let c = UdpSocket::bind("127.0.0.1:0").unwrap();
    c.send_to(b"q", ("127.0.0.1", port)).unwrap();
    let mut buf = [0u8; 4];
    let (n, _) = main.udp.as_ref().unwrap().recv_from(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"q");
}

#[test]
fn translated_a_udp_only_listener_registers_its_own_key_and_drops_it_with_the_stack() {
    let reg = Registry::open(&home(), "doze").with_net(TRANSLATED_LOOPBACK);
    let d = decl("sink", Some(8125), 0, vec![on("main", 0, Transport::Udp)]);
    let p = plan("shop", &[d], Addressing::Own).unwrap();
    let bound = bind(&p, &reg, &tcp_backend).unwrap();
    let main = &bound.instances["sink"].listeners["main"];
    assert!(main.socket.is_none(), "no TCP for a UDP-only listener");
    assert_eq!(main.public.port(), 8125);
    let private = main.udp.as_ref().unwrap().local_addr().unwrap().port();
    let ports = reg.snapshot()["sink.shop.doze"].ports.clone();
    assert_eq!(ports.get("8125/udp"), Some(&private), "{ports:?}");
    assert!(!ports.contains_key("8125"), "{ports:?}");
    drop(bound);
    assert!(!reg.snapshot().contains_key("sink.shop.doze"));
}
