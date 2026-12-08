//! The guest protocol's network requests, as they read on the wire.
#![allow(clippy::unwrap_used, clippy::too_many_lines)] // WHY: a test of fixed lines

use doze_containers_proto::guest::{Answer, Frame, NetworkListing, NetworkSpec, Op, Request};
use doze_containers_proto::wire::{decode, encode};
use doze_runspec::Protocol;
use doze_runspec::net::{
    DnsView, Interface, Mac, NameRecord, NetworkPolicy, Policy, Published, Route, Zone,
};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

fn spec() -> NetworkSpec {
    NetworkSpec {
        name: "front".into(),
        bridge: "br-0123456789ab".into(),
        addresses: vec!["172.18.0.1/16".parse().unwrap()],
        mtu: 1500,
        inter_container: true,
    }
}

fn interface() -> Interface {
    Interface {
        name: "eth1".into(),
        network: "front".into(),
        bridge: "br-0123456789ab".into(),
        mac: Mac([0x02, 0x42, 0xac, 0x12, 0x00, 0x03]),
        mtu: 1500,
        addresses: vec!["172.18.0.3/16".parse().unwrap()],
    }
}

fn route() -> Route {
    Route {
        destination: None,
        gateway: "172.18.0.1".parse().unwrap(),
        interface: "eth1".into(),
    }
}

#[test]
fn networks_on_the_wire() {
    let create = Request {
        id: 20,
        op: Op::NetworkCreate(spec()),
    };
    assert_eq!(
        line(&create),
        r#"{"id":20,"op":"network-create","name":"front","bridge":"br-0123456789ab","addresses":["172.18.0.1/16"],"mtu":1500,"inter_container":true}"#
    );
    // Left out: no addresses, 1500, containers may talk.
    let plain: Request =
        decode(br#"{"id":20,"op":"network-create","name":"n","bridge":"br0"}"#).unwrap();
    assert_eq!(
        plain.op,
        Op::NetworkCreate(NetworkSpec {
            name: "n".into(),
            bridge: "br0".into(),
            addresses: vec![],
            mtu: 1500,
            inter_container: true
        })
    );
    assert_eq!(
        line(&Request {
            id: 21,
            op: Op::NetworkRemove {
                name: "front".into()
            }
        }),
        r#"{"id":21,"op":"network-remove","name":"front"}"#
    );
    assert_eq!(
        line(&Request {
            id: 22,
            op: Op::NetworkList
        }),
        r#"{"id":22,"op":"network-list"}"#
    );
    let listed = Frame::Ok {
        id: 22,
        answer: Answer::Networks(vec![NetworkListing {
            spec: spec(),
            endpoints: vec![("web".into(), "eth0".into())],
        }]),
    };
    assert_eq!(
        line(&listed),
        r#"{"ok":{"id":22,"answer":{"networks":[{"name":"front","bridge":"br-0123456789ab","addresses":["172.18.0.1/16"],"mtu":1500,"inter_container":true,"endpoints":[["web","eth0"]]}]}}}"#
    );
    assert_eq!(decode::<Frame>(line(&listed).as_bytes()).unwrap(), listed);
}

#[test]
fn connecting_and_disconnecting_a_running_container() {
    let connect = Request {
        id: 23,
        op: Op::NetworkConnect {
            container: "web".into(),
            interface: interface(),
            routes: vec![route()],
            hosts: Some("127.0.0.1\tlocalhost\n".into()),
            resolv_conf: Some("nameserver 127.0.0.11\n".into()),
        },
    };
    assert_eq!(
        line(&connect),
        r#"{"id":23,"op":"network-connect","container":"web","interface":{"name":"eth1","network":"front","bridge":"br-0123456789ab","mac":"02:42:ac:12:00:03","mtu":1500,"addresses":["172.18.0.3/16"]},"routes":[{"destination":null,"gateway":"172.18.0.1","interface":"eth1"}],"hosts":"127.0.0.1\tlocalhost\n","resolv_conf":"nameserver 127.0.0.11\n"}"#
    );
    assert_eq!(
        decode::<Request>(line(&connect).as_bytes()).unwrap(),
        connect
    );
    let disconnect = Request {
        id: 24,
        op: Op::NetworkDisconnect {
            container: "web".into(),
            interface: "eth1".into(),
            routes: vec![],
            hosts: None,
            resolv_conf: None,
        },
    };
    assert_eq!(
        line(&disconnect),
        r#"{"id":24,"op":"network-disconnect","container":"web","interface":"eth1","routes":[]}"#
    );
    let bare: Request =
        decode(br#"{"id":24,"op":"network-disconnect","container":"web","interface":"eth1"}"#)
            .unwrap();
    assert_eq!(bare, disconnect);
}

#[test]
fn a_dns_view_is_replaced_whole() {
    let view = DnsView {
        zones: vec![Zone {
            network: "front".into(),
            records: vec![NameRecord {
                name: "web".into(),
                addresses: vec!["172.18.0.2".parse().unwrap()],
            }],
            reverse: vec![("172.18.0.2".parse().unwrap(), "web.front".into())],
        }],
        upstream: vec!["192.168.64.1".parse().unwrap()],
        forward: true,
    };
    let replace = Request {
        id: 25,
        op: Op::DnsReplace {
            container: "client".into(),
            view,
        },
    };
    assert_eq!(
        line(&replace),
        r#"{"id":25,"op":"dns-replace","container":"client","view":{"zones":[{"network":"front","records":[{"name":"web","addresses":["172.18.0.2"]}],"reverse":[["172.18.0.2","web.front"]]}],"upstream":["192.168.64.1"],"forward":true}}"#
    );
    assert_eq!(
        decode::<Request>(line(&replace).as_bytes()).unwrap(),
        replace
    );
}

#[test]
fn the_firewall_is_the_policy_and_nothing_else() {
    let policy = Policy {
        networks: vec![NetworkPolicy {
            name: "front".into(),
            bridge: "br-0123456789ab".into(),
            subnets: vec!["172.18.0.0/16".parse().unwrap()],
            gateways: vec!["172.18.0.1".parse().unwrap()],
            internal: false,
            inter_container: true,
            masquerade: true,
        }],
        published: vec![Published {
            container: "web".into(),
            host_ip: "0.0.0.0".parse().unwrap(),
            host_port: 8080,
            protocol: Protocol::Tcp,
            container_ip: "172.18.0.2".parse().unwrap(),
            container_port: 80,
        }],
        host_addresses: vec!["192.168.64.3".parse().unwrap()],
        named: Vec::new(),
    };
    let firewall = Request {
        id: 26,
        op: Op::Firewall { policy },
    };
    assert_eq!(
        line(&firewall),
        r#"{"id":26,"op":"firewall","policy":{"networks":[{"name":"front","bridge":"br-0123456789ab","subnets":["172.18.0.0/16"],"gateways":["172.18.0.1"],"internal":false,"inter_container":true,"masquerade":true}],"published":[{"container":"web","host_ip":"0.0.0.0","host_port":8080,"protocol":"Tcp","container_ip":"172.18.0.2","container_port":80}],"host_addresses":["192.168.64.3"]}}"#
    );
    assert_eq!(
        decode::<Request>(line(&firewall).as_bytes()).unwrap(),
        firewall
    );
}
