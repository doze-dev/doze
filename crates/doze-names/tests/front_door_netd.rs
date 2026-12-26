//! The network daemon's own front door (`FrontConfig::for_netd`), on loopback in place of the gateway: http and https by
//! name with no other doze program there, on ports the system picks, recorded where only the daemon's table looks.
#![cfg(feature = "serve")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod front_door_support;

use doze_names::ca::Ca;
use doze_names::front_door::{FrontConfig, serve};
use doze_names::{Name, Registry};
use front_door_support::{backend, get, https_get, scratch, until};
use std::net::Ipv4Addr;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemon_fronts_a_containers_name_by_itself() {
    let home = scratch("netd");
    let engine = Registry::open(&home, "doze-containers");
    let web = engine.claim(&Name::qualified("web", "containers")).unwrap();
    web.route(&backend("web").await.to_string()).unwrap();
    let ca = Ca::load_or_create(&home.join("ca")).unwrap();
    let netd = Registry::open(&home, "doze-netd");
    let mut door = serve(FrontConfig::for_netd(
        &netd,
        &home.join("ca"),
        Ipv4Addr::LOCALHOST,
    ));
    assert!(door.bound(Duration::from_secs(5)).await);
    let at = |key: &str| netd.snapshot().get(key).map(|e| e.target.clone());
    until(|| at("_ingress_netd").is_some() && at("_ingress_netd_tls").is_some()).await;
    let (plain, tls) = (
        at("_ingress_netd").unwrap(),
        at("_ingress_netd_tls").unwrap(),
    );
    for a in [&plain, &tls] {
        assert!(a.starts_with("127.0.0.1:") && !a.ends_with(":0"), "{a}");
    }
    assert!(
        netd.ingress_holder().is_none() && netd.ingress_tls_holder().is_none(),
        "nobody takes it for the machine's port 80"
    );
    assert!(netd.netd_ingress_holder().is_some());

    let (status, body) = get(&plain, "web.containers.doze").await;
    assert!(status.contains("200"), "{status}");
    assert_eq!(body, "web web.containers.doze");
    let (status, body) = https_get(&tls, "web.containers.doze", Some(ca.root_der()))
        .await
        .unwrap();
    assert!(status.contains("200"), "{status}");
    assert_eq!(body, "web web.containers.doze");

    door.close().await;
    assert_eq!(at("_ingress_netd"), None, "its record goes with it");
}
