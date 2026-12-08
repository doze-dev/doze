//! The front door's index page (a name with no route: `containers.doze`, held exact, lists what runs under it) and a
//! route to a backend that speaks only TLS (`https+insecure://`, a container's https port), against real sockets on
//! free loopback ports and private homes.
#![cfg(feature = "serve")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod front_door_support;

use doze_names::ca::Ca;
use doze_names::front_door::serve;
use doze_names::{Name, Registry, Tier};
use front_door_support::{backend, config, get, scratch, until};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn get_html(addr: &str, host: &str) -> (String, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req =
        format!("GET / HTTP/1.1\r\nHost: {host}\r\nAccept: text/html\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_string(&mut out)).await;
    let status = out.lines().next().unwrap_or_default().to_string();
    (status, out)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_containers_index_lists_what_runs_under_it_and_a_miss_says_what_is_fronted() {
    let home = scratch("index");
    let engine = Registry::open(&home, "doze-containers");
    let index = engine
        .claim(&Name {
            host: "containers.doze".into(),
            tier: Tier::Qualified,
        })
        .unwrap();
    index.exact().unwrap();
    engine
        .claim(&Name::qualified("web", "containers"))
        .unwrap()
        .route(&backend("web").await.to_string())
        .unwrap();
    let cfg = config(&engine, &home.join("ca"));
    let plain = cfg.plain.clone();
    let mut door = serve(cfg);
    assert!(door.bound(Duration::from_secs(5)).await);
    let (status, page) = get_html(&plain, "containers.doze").await;
    assert!(status.contains("200"), "{status}");
    assert!(page.contains("text/html"), "{page}");
    assert!(
        page.contains("href=\"http://web.containers.doze/\""),
        "{page}"
    );
    assert!(!page.contains("<script"));
    // A client that does not ask for HTML gets the list as text.
    let (status, body) = get(&plain, "containers.doze").await;
    assert!(
        status.contains("200") && body.contains("http://web.containers.doze"),
        "{status} {body}"
    );
    // A miss is a 404 with the same list.
    let (status, page) = get_html(&plain, "nothing.doze").await;
    assert!(
        status.contains("404") && page.contains("Nothing answers for <b>nothing.doze</b>"),
        "{page}"
    );
    // The proxied name is still proxied.
    let (status, body) = get(&plain, "web.containers.doze").await;
    assert!(
        status.contains("200") && body == "web web.containers.doze",
        "{status} {body}"
    );
    door.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_route_to_a_tls_backend_is_spoken_to_over_tls_with_its_own_certificate() {
    // The backend that speaks only TLS: another front door, in a home of its own, with an authority this one does
    // not trust.
    let far = scratch("tls-far");
    let far_reg = Registry::open(&far, "far");
    far_reg
        .claim(&Name::qualified("web", "containers"))
        .unwrap()
        .route(&backend("tls-web").await.to_string())
        .unwrap();
    Ca::load_or_create(&far.join("ca")).unwrap();
    let far_cfg = config(&far_reg, &far.join("ca"));
    let far_tls = far_cfg.tls.clone();
    let mut far_door = serve(far_cfg);
    assert!(far_door.bound(Duration::from_secs(5)).await);
    until(|| far_reg.ingress_tls_holder().is_some()).await;

    let home = scratch("tls-near");
    let reg = Registry::open(&home, "doze-containers");
    reg.claim(&Name::qualified("web", "containers"))
        .unwrap()
        .route(&format!("{}{far_tls}", doze_names::front::TLS_UNCHECKED))
        .unwrap();
    let cfg = config(&reg, &home.join("ca"));
    let plain = cfg.plain.clone();
    let mut door = serve(cfg);
    assert!(door.bound(Duration::from_secs(5)).await);
    let (status, body) = get(&plain, "web.containers.doze").await;
    assert!(
        status.contains("200") && body == "tls-web web.containers.doze",
        "{status} {body}"
    );
    door.close().await;
    far_door.close().await;
}
