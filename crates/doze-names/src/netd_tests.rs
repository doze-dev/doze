//! Go's netd_test.go, ported, and the daemon's two small parsers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use super::*;
use crate::Name;
use crate::pool::LOOPBACK;
use crate::registry::FILE_NAME;
use crate::registry::tests::home;
use crate::resolver::tests::serve_free;
use crate::upstream::Upstreams;
use crate::wire::TYPE_A;
use crate::wire::tests::{ancount, query, rcode, soa};
use std::net::SocketAddr;
use tokio::net::UdpSocket;

async fn ask(addr: SocketAddr, host: &str) -> Vec<u8> {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    sock.connect(addr).await.unwrap();
    sock.send(&query(host, TYPE_A)).await.unwrap();
    let mut buf = vec![0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(2), sock.recv(&mut buf))
        .await
        .expect("no answer")
        .unwrap();
    buf.truncate(n);
    buf
}

/// TestTheNetworkDaemonAnswersTheZoneWhenNoProgramDoes (the forwarding half is the resolver's own test).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemon_answers_the_zone_when_no_program_does() {
    let h = home();
    let (netd, addr) = serve_free(|a| {
        let mut cfg = zone_config(&h.join(FILE_NAME));
        cfg.addr = a.to_string();
        cfg.upstreams = Arc::new(Upstreams::fixed(vec![]));
        cfg
    })
    .await;
    let nx = ask(addr, "web.shop.doze").await;
    assert_eq!(rcode(&nx), 3, "nothing runs: NXDOMAIN");
    assert_eq!(
        soa(&nx).map(|s| (s.0, s.1)),
        Some(("doze".to_string(), 1)),
        "with the zone's SOA, so a cache keeps it for a second"
    );
    let mut r = Registry::open(&h, "doze");
    r.net = LOOPBACK;
    assert_eq!(r.resolver_holder().map(|e| e.owner).as_deref(), Some(OWNER));

    // A stack comes up: answered from the registry at once, nothing restarted.
    let web = r.claim(&Name::qualified("web", "shop")).unwrap();
    let resp = ask(addr, "web.shop.doze").await;
    assert_eq!(ancount(&resp), 1);
    assert_eq!(&resp[resp.len() - 4..], &web.ip.octets());

    // The program's own resolver stands by behind the daemon and takes over when it goes.
    let mut peer_cfg = ResolverConfig::from_registry(&r);
    peer_cfg.addr = addr.to_string();
    peer_cfg.upstreams = Arc::new(Upstreams::fixed(vec![]));
    let mut peer = serve(peer_cfg);
    assert!(
        !peer.bound(Duration::from_millis(200)).await,
        "a program took the resolver from the daemon"
    );
    netd.close().await;
    assert!(
        peer.bound(Duration::from_secs(5)).await,
        "the program never took over"
    );
    peer.close().await;
}

#[test]
fn a_connection_opens_on_a_bare_syn() {
    let mut p = vec![0u8; 40];
    p[0] = 0x45;
    p[9] = 6;
    p[33] = 0x02;
    assert!(first_packet(&p));
    p[33] = 0x12; // SYN+ACK: the answer, not an opening
    assert!(!first_packet(&p));
    p[33] = 0x02;
    p[9] = 17;
    assert!(!first_packet(&p), "not TCP");
    assert!(!first_packet(&p[..20]), "too short");
    assert!(!first_packet(&[]));
}

#[test]
fn the_block_is_free_unless_something_more_specific_routes_it() {
    let default = "   route to: 198.19.0.10\ndestination: default\n       mask: default\n    gateway: 192.168.1.1\n  interface: en0\n";
    assert_eq!(route_owner(default), None);
    let taken = "   route to: 198.19.0.10\ndestination: 198.19.0.0\n       mask: 255.255.128.0\n  interface: utun7\n";
    assert_eq!(route_owner(taken).as_deref(), Some("198.19.0.0 on utun7"));
    assert_eq!(
        route_owner(""),
        None,
        "route failed: nothing to say it is taken"
    );
}

/// netd and a block another program holds, as a state table. Starting with the block free: it starts at once, says
/// nothing, sleeps never. Held, then freed after some looks: it says once who holds it, waits 10 s, then twice as long
/// each look up to 60 s, says when it is free, and starts with no kick from anyone. Held by one program and then
/// another: it says so again. (Once running, the block is netd's own route: there is nothing to look at again.)
#[test]
fn a_held_block_is_waited_out_in_the_process_with_backoff_and_said_once() {
    use std::cell::RefCell;
    // (the row, what route -n get says at each look, how many lines it says, how long it sleeps between looks)
    type Row<'a> = (&'a str, Vec<Option<&'a str>>, usize, Vec<u64>);
    let rows: [Row<'_>; 4] = [
        ("free at start", vec![None], 0, vec![]),
        ("held once", vec![Some("utun9"), None], 2, vec![10]),
        (
            "held a long time",
            vec![
                Some("utun9"),
                Some("utun9"),
                Some("utun9"),
                Some("utun9"),
                Some("utun9"),
                Some("utun9"),
                None,
            ],
            2,
            vec![10, 20, 40, 60, 60, 60],
        ),
        (
            "held by one, then another",
            vec![Some("utun9"), Some("utun3"), None],
            3,
            vec![10, 20],
        ),
    ];
    for (name, owners, said, slept) in rows {
        let left = RefCell::new(owners.clone());
        let (logs, sleeps) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
        let looks = wait_for_block(
            "198.19.0.0/16",
            &|| left.borrow_mut().remove(0).map(str::to_owned),
            &|d| sleeps.borrow_mut().push(d.as_secs()),
            &|l| logs.borrow_mut().push(l),
        );
        assert_eq!(looks as usize, owners.len(), "{name}");
        assert_eq!(*sleeps.borrow(), slept, "{name}");
        let logs = logs.borrow();
        assert_eq!(logs.len(), said, "{name}: {logs:?}");
        if said > 0 {
            assert!(
                logs[0].contains("utun9") && logs[0].contains("waiting for it to be free"),
                "{logs:?}"
            );
            assert!(
                logs.last().unwrap().contains("is free now; starting"),
                "{logs:?}"
            );
        }
    }
}
