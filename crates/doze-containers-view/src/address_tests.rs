#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::container;
use doze_containers_proto::control::{ContainerPhase, NameView};
use doze_runspec::{HostPort, PortMapping, Protocol};

fn named(c: &mut ContainerView, host: &str, ports: &[u16]) {
    c.names = vec![NameView {
        host: host.into(),
        ports: ports.to_vec(),
        ..NameView::default()
    }];
    c.hostname = Some(host.into());
}

fn publish(c: &mut ContainerView, host: HostPort, inside: u16, protocol: Protocol) {
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: host,
        container_port: inside,
        protocol,
    });
}

fn one(image: &str, name: &str) -> ContainerView {
    let mut c = container(name, ContainerPhase::Running);
    c.image = image.into();
    c
}

#[test]
fn a_database_is_reached_at_its_own_port_never_80() {
    let mut db = one("postgres:16-alpine", "db");
    named(&mut db, "db.containers.doze", &[5432]);
    let a = of(&db, true).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str(), a.web),
        ("db.containers.doze:5432", "db.containers.doze:5432", false)
    );
    assert_eq!(
        connect(&db, &a).unwrap(),
        "psql -h db.containers.doze -p 5432 -U postgres"
    );
    // Fronted or not: its port never needed the front door.
    assert_eq!(of(&db, false).unwrap().shown, "db.containers.doze:5432");
    // Published elsewhere on this Mac, it is still its own port at its name; the mapping is said on its own.
    let mut cache = one("redis:7-alpine", "cache");
    named(&mut cache, "cache.containers.doze", &[]);
    publish(&mut cache, HostPort::Fixed(16379), 6379, Protocol::Tcp);
    assert_eq!(
        of(&cache, true).unwrap().shown,
        "cache.containers.doze:6379"
    );
    assert_eq!(published(&cache), ["localhost:16379 → 6379"]);
    assert_eq!(
        connect(&cache, &of(&cache, true).unwrap()).unwrap(),
        "redis-cli -h cache.containers.doze -p 6379"
    );
}

#[test]
fn a_web_server_is_its_name_and_copies_with_its_scheme() {
    let mut web = one("nginx:alpine", "web");
    named(&mut web, "web.containers.doze", &[]);
    publish(&mut web, HostPort::Fixed(18480), 80, Protocol::Tcp);
    let a = of(&web, true).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str(), a.web),
        ("web.containers.doze", "http://web.containers.doze", true)
    );
    assert_eq!(connect(&web, &a), None);
    assert_eq!(published(&web), ["localhost:18480 → 80"]);
    // Nothing holds the front door: the published host port, which the network carries at the name.
    let a = of(&web, false).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str()),
        (
            "web.containers.doze:18480",
            "http://web.containers.doze:18480"
        )
    );
    web.request.ports.clear();
    assert_eq!(of(&web, false).unwrap().note, Some(NO_FRONT_DOOR));
    // https when its web port speaks only TLS.
    web.names[0].https = true;
    web.names[0].port = Some(8443);
    assert_eq!(of(&web, true).unwrap().copy, "https://web.containers.doze");
}

#[test]
fn an_unknown_image_is_web_only_once_its_web_port_is_known() {
    let mut api = one("node:22-alpine", "api");
    named(&mut api, "api.shop.containers.doze", &[3000, 9090]);
    let a = of(&api, true).unwrap();
    assert_eq!(a.shown, "api.shop.containers.doze:3000");
    assert_eq!(a.more, ["api.shop.containers.doze:9090"]);
    assert_eq!(cell(Some(&a)), "api.shop.containers.doze:3000 +1");
    assert_eq!(
        connect(&api, &a).unwrap(),
        "nc -vz api.shop.containers.doze 3000"
    );
    api.names[0].port = Some(3000);
    let a = of(&api, true).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.web),
        ("api.shop.containers.doze", true)
    );
}

#[test]
fn the_request_gives_the_ports_an_older_engine_does_not_say() {
    let mut db = one("postgres", "db");
    named(&mut db, "db.containers.doze", &[]);
    assert_eq!(
        of(&db, true).unwrap().shown,
        "db.containers.doze",
        "no port known: the name alone"
    );
    db.request.expose = vec!["5432/tcp".into(), "53/udp".into()];
    assert_eq!(own_ports(&db), [5432]);
    assert_eq!(of(&db, true).unwrap().shown, "db.containers.doze:5432");
}

#[test]
fn without_a_name_the_published_port_is_the_way_in_and_a_picked_port_is_never_said() {
    let mut db = one("postgres", "db");
    publish(&mut db, HostPort::Any, 8080, Protocol::Tcp);
    assert_eq!(
        of(&db, true),
        None,
        "a port the engine picked is no address"
    );
    assert!(published(&db).is_empty());
    assert_eq!(cell(None), "-");
    publish(&mut db, HostPort::Fixed(15432), 5432, Protocol::Tcp);
    let a = of(&db, true).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.note),
        ("localhost:15432", Some(NO_NAME))
    );
    assert_eq!(
        connect(&db, &a).unwrap(),
        "psql -h localhost -p 15432 -U postgres"
    );
    let mut web = one("nginx", "web");
    publish(&mut web, HostPort::Fixed(8080), 80, Protocol::Tcp);
    assert_eq!(of(&web, true).unwrap().copy, "http://localhost:8080");
    publish(&mut web, HostPort::Fixed(5353), 53, Protocol::Udp);
    assert_eq!(published(&web)[1], "localhost:5353 → 53/udp");
}

/// A stack fronts its container's port as http by the stack's name (`mail.post.doze`); the port it publishes is the
/// stack's plumbing on 127.0.0.1, picked at random, and is never said (post-mail once showed `49207→8025`).
#[test]
fn a_stacks_container_is_its_stacks_name_never_its_private_port() {
    let mut mail = one("axllent/mailpit", "post-mail");
    mail.stack = Some("post".into());
    mail.request
        .labels
        .insert("dev.doze.stack".into(), "post".into());
    mail.request
        .labels
        .insert("dev.doze.block".into(), "mail".into());
    publish(&mut mail, HostPort::Fixed(49207), 8025, Protocol::Tcp);
    let a = of(&mail, true).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str(), a.web),
        ("mail.post.doze", "http://mail.post.doze", true)
    );
    assert!(
        published(&mail).is_empty(),
        "the stack's private port is not the person's"
    );
    assert_eq!(
        of(&mail, false),
        None,
        "names off: the stack's own port, which the engine does not know"
    );
    mail.request.ports.clear();
    assert_eq!(of(&mail, true), None, "a block with no port is not fronted");
}

#[test]
fn a_narrow_window_cuts_the_zone_never_the_port() {
    assert_eq!(narrow("db.containers.doze:5432"), "db…:5432");
    assert_eq!(narrow("web.containers.doze"), "web…");
    assert_eq!(narrow("api.shop.containers.doze:3000 +1"), "api…:3000 +1");
    assert_eq!(narrow("localhost:15432"), ":15432");
    assert_eq!(narrow("-"), "-");
}

#[test]
fn images_are_known_by_their_repository_alone() {
    assert_eq!(
        kind("docker.io/library/postgres:17@sha256:ab"),
        Kind::Client(Client::Psql)
    );
    assert_eq!(kind("bitnami/mariadb"), Kind::Client(Client::Mysql));
    assert_eq!(kind("valkey/valkey:8"), Kind::Client(Client::ValkeyCli));
    assert_eq!(kind("localhost:5000/nginx"), Kind::Web);
    assert_eq!(kind("ghcr.io/acme/api:1"), Kind::Other);
}
