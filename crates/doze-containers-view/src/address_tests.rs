#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::container::tests::container;
use doze_containers_proto::control::{ContainerPhase, NameView};
use doze_runspec::{HostPort, PortMapping, Protocol};

fn named(c: &mut Container, host: &str, ports: &[u16]) {
    c.names = vec![NameView {
        host: host.into(),
        ports: ports.to_vec(),
        ..NameView::default()
    }];
    c.hostname = Some(host.into());
}

fn publish(c: &mut Container, host: HostPort, inside: u16, protocol: Protocol) {
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: host,
        container_port: inside,
        protocol,
    });
}

fn one(image: &str, name: &str) -> Container {
    let mut c = container(name, ContainerPhase::Running);
    c.image = image.into();
    c
}

#[test]
fn a_database_is_reached_at_its_own_port_never_80() {
    let mut db = one("postgres:16-alpine", "db");
    named(&mut db, "db.containers.doze", &[5432]);
    let a = of(&db, Here::Fronted).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str(), a.web),
        ("db.containers.doze:5432", "db.containers.doze:5432", false)
    );
    assert_eq!(
        connect(&db, &a).unwrap(),
        "psql -h db.containers.doze -p 5432 -U postgres"
    );
    // Fronted or not: its port never needed the front door.
    assert_eq!(
        of(&db, Here::Ports).unwrap().shown,
        "db.containers.doze:5432"
    );
    // Published elsewhere on this Mac, it is still its own port at its name; the mapping is said on its own.
    let mut cache = one("redis:7-alpine", "cache");
    named(&mut cache, "cache.containers.doze", &[]);
    publish(&mut cache, HostPort::Fixed(16379), 6379, Protocol::Tcp);
    assert_eq!(
        of(&cache, Here::Fronted).unwrap().shown,
        "cache.containers.doze:6379"
    );
    assert_eq!(published(&cache), ["localhost:16379 → 6379"]);
    assert_eq!(
        connect(&cache, &of(&cache, Here::Fronted).unwrap()).unwrap(),
        "redis-cli -h cache.containers.doze -p 6379"
    );
}

#[test]
fn a_web_server_is_its_name_and_copies_with_its_scheme() {
    let mut web = one("nginx:alpine", "web");
    named(&mut web, "web.containers.doze", &[]);
    publish(&mut web, HostPort::Fixed(18480), 80, Protocol::Tcp);
    let a = of(&web, Here::Fronted).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str(), a.web),
        ("web.containers.doze", "http://web.containers.doze", true)
    );
    assert_eq!(connect(&web, &a), None);
    assert_eq!(published(&web), ["localhost:18480 → 80"]);
    // Nothing holds the front door: the published host port, which the network carries at the name.
    let a = of(&web, Here::Ports).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str()),
        (
            "web.containers.doze:18480",
            "http://web.containers.doze:18480"
        )
    );
    web.request.ports.clear();
    assert_eq!(of(&web, Here::Ports).unwrap().note, Some(NO_FRONT_DOOR));
    // https when its web port speaks only TLS.
    web.names[0].https = true;
    web.names[0].port = Some(8443);
    assert_eq!(
        of(&web, Here::Fronted).unwrap().copy,
        "https://web.containers.doze"
    );
}

#[test]
fn an_unknown_image_is_web_only_once_its_web_port_is_known() {
    let mut api = one("node:22-alpine", "api");
    named(&mut api, "api.shop.containers.doze", &[3000, 9090]);
    let a = of(&api, Here::Fronted).unwrap();
    assert_eq!(a.shown, "api.shop.containers.doze:3000");
    assert_eq!(a.more, ["api.shop.containers.doze:9090"]);
    assert_eq!(cell(Some(&a)), "api.shop.containers.doze:3000 +1");
    assert_eq!(
        connect(&api, &a).unwrap(),
        "nc -vz api.shop.containers.doze 3000"
    );
    api.names[0].port = Some(3000);
    let a = of(&api, Here::Fronted).unwrap();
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
        of(&db, Here::Fronted).unwrap().shown,
        "db.containers.doze",
        "no port known: the name alone"
    );
    db.request.expose = vec!["5432/tcp".into(), "53/udp".into()];
    assert_eq!(own_ports(&db), [5432]);
    assert_eq!(
        of(&db, Here::Fronted).unwrap().shown,
        "db.containers.doze:5432"
    );
}

#[test]
fn without_a_name_the_published_port_is_the_way_in_and_a_picked_port_is_never_said() {
    let mut db = one("postgres", "db");
    publish(&mut db, HostPort::Any, 8080, Protocol::Tcp);
    assert_eq!(
        of(&db, Here::Fronted),
        None,
        "a port the engine picked is no address"
    );
    assert!(published(&db).is_empty());
    assert_eq!(cell(None), "-");
    publish(&mut db, HostPort::Fixed(15432), 5432, Protocol::Tcp);
    let a = of(&db, Here::Fronted).unwrap();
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
    assert_eq!(
        of(&web, Here::Fronted).unwrap().copy,
        "http://localhost:8080"
    );
    publish(&mut web, HostPort::Fixed(5353), 53, Protocol::Udp);
    assert_eq!(published(&web)[1], "localhost:5353 → 53/udp");
}

/// A stack fronts its container's port as http by the stack's name (`mail.post.doze`); the port it publishes is the
/// stack's plumbing on 127.0.0.1, picked at random, and is never said (post-mail once showed `49207→8025`).
#[test]
fn a_stacks_container_is_its_stacks_name_never_its_private_port() {
    let mut mail = one("axllent/mailpit", "post-mail");
    crate::container::tests::stack(&mut mail, "post");
    crate::container::tests::block(&mut mail, "mail");
    publish(&mut mail, HostPort::Fixed(49207), 8025, Protocol::Tcp);
    let a = of(&mail, Here::Fronted).unwrap();
    assert_eq!(
        (a.shown.as_str(), a.copy.as_str(), a.web),
        ("mail.post.doze", "http://mail.post.doze", true)
    );
    assert!(
        published(&mail).is_empty(),
        "the stack's private port is not the person's"
    );
    assert_eq!(
        of(&mail, Here::Ports),
        None,
        "names off: the stack's own port, which the engine does not know"
    );
    assert!(
        unsaid(&mail, Here::Ports) && !unsaid(&mail, Here::Fronted),
        "it is said so"
    );
    mail.request.ports.clear();
    assert_eq!(
        of(&mail, Here::Fronted),
        None,
        "a block with no port is not fronted"
    );
}

#[test]
fn a_narrow_window_cuts_the_zone_never_the_port() {
    assert_eq!(narrow("db.containers.doze:5432"), "db…:5432");
    assert_eq!(narrow("web.containers.doze"), "web…");
    assert_eq!(narrow("api.shop.containers.doze:3000 +1"), "api…:3000 +1");
    assert_eq!(narrow("localhost:15432"), ":15432");
    assert_eq!(narrow("-"), "-");
}

/// "Also at" never repeats the address, nor itself: happy_kare (nginx at `-p 8080:8080`, nothing holding the front
/// door) once showed `happy-kare.containers.doze:8080` as both, and `+1` in the list. Front door held or not ×
/// published or not × names on or off, for a web server on 8080 and a database.
#[test]
fn also_at_never_repeats_the_address() {
    const HK: &str = "happy-kare.containers.doze";
    const DB: &str = "db.containers.doze";
    // (image, its port, published as, names on, fronted) → (shown, also at)
    type Want = Option<(&'static str, &'static [&'static str])>;
    type Case = (&'static str, u16, Option<u16>, bool, bool, Want);
    #[rustfmt::skip]
    let rows: [Case; 16] = [
        ("nginx", 8080, Some(8080), true, true, Some((HK, &["happy-kare.containers.doze:8080"]))),
        ("nginx", 8080, Some(8080), true, false, Some(("happy-kare.containers.doze:8080", &[]))),
        ("nginx", 8080, None, true, true, Some((HK, &["happy-kare.containers.doze:8080"]))),
        ("nginx", 8080, None, true, false, Some((HK, &["happy-kare.containers.doze:8080"]))),
        ("nginx", 8080, Some(18080), true, false, Some(("happy-kare.containers.doze:18080", &["happy-kare.containers.doze:8080"]))),
        ("nginx", 8080, Some(8080), false, true, Some(("localhost:8080", &[]))),
        ("nginx", 8080, Some(8080), false, false, Some(("localhost:8080", &[]))),
        ("nginx", 8080, None, false, true, None),
        ("nginx", 8080, None, false, false, None),
        ("postgres", 5432, Some(5432), true, true, Some(("db.containers.doze:5432", &[]))),
        ("postgres", 5432, Some(5432), true, false, Some(("db.containers.doze:5432", &[]))),
        ("postgres", 5432, Some(15432), true, false, Some(("db.containers.doze:5432", &[]))),
        ("postgres", 5432, None, true, true, Some(("db.containers.doze:5432", &[]))),
        ("postgres", 5432, None, true, false, Some(("db.containers.doze:5432", &[]))),
        ("postgres", 5432, Some(5432), false, false, Some(("localhost:5432", &[]))),
        ("postgres", 5432, None, false, false, None),
    ];
    for (image, port, host, names_on, fronted, want) in rows {
        let mut c = one(image, "c");
        c.request.expose = vec![format!("{port}/tcp")];
        if names_on {
            named(&mut c, if image == "nginx" { HK } else { DB }, &[port]);
        }
        if let Some(h) = host {
            publish(&mut c, HostPort::Fixed(h), port, Protocol::Tcp);
        }
        let got = of(&c, Here::of(true, fronted));
        let case = format!("{image} {port} published {host:?} names {names_on} fronted {fronted}");
        assert_eq!(
            got.as_ref().map(|a| (a.shown.as_str(), a.more.clone())),
            want.map(|(s, m)| (s, m.iter().map(|x| (*x).to_owned()).collect())),
            "{case}"
        );
        if let Some(a) = got {
            let mut all: Vec<String> = a.more.iter().map(|m| same(m)).collect();
            all.push(same(&a.shown));
            all.sort();
            all.dedup();
            assert_eq!(all.len(), a.more.len() + 1, "{case}: distinct");
            let plus = cell(Some(&a));
            assert_eq!(plus.contains(" +"), !a.more.is_empty(), "{case}: {plus}");
        }
    }
}

/// Where names do not work, a container is said as one with no name would be: its published port, or nothing; and never
/// a name, in no field, whatever it is and however it is published.
#[test]
fn where_names_do_not_work_none_is_ever_said() {
    for (image, port) in [
        ("nginx", 80),
        ("nginx", 8080),
        ("postgres", 5432),
        ("me/x", 9000),
    ] {
        for host in [None, Some(HostPort::Any), Some(HostPort::Fixed(18_080))] {
            for https in [false, true] {
                let mut c = one(image, "c");
                named(&mut c, "c.containers.doze", &[port]);
                c.names[0].https = https;
                c.names[0].port = (image != "postgres").then_some(port);
                c.request.expose = vec![format!("{port}/tcp")];
                if let Some(h) = &host {
                    publish(&mut c, *h, port, Protocol::Tcp);
                }
                c.listening = Some(vec![port]);
                let case = format!("{image} {port} published {host:?} https {https}");
                let got = of(&c, Here::Off);
                let fixed = matches!(host, Some(HostPort::Fixed(_)));
                assert_eq!(got.is_some(), fixed, "{case}");
                if let Some(a) = &got {
                    assert_eq!(a.shown, "localhost:18080", "{case}");
                    assert_eq!(a.note, Some(names::NOT_HERE), "{case}");
                    assert!(
                        !format!("{a:?}").contains("containers.doze"),
                        "{case}: {a:?}"
                    );
                }
                for l in crate::listening::of(&c, Here::Off).unwrap() {
                    assert!(
                        !l.said().contains("containers.doze"),
                        "{case}: {}",
                        l.said()
                    );
                    assert_eq!(l.at.is_some(), fixed, "{case}");
                }
                assert!(
                    crate::page::can_sleep(&c, Here::Off),
                    "{case}: another container wakes it by its name"
                );
            }
        }
    }
}

#[test]
fn addresses_are_compared_without_scheme_root_dot_or_case() {
    for (a, b) in [
        ("http://Web.containers.doze", "web.containers.doze"),
        ("web.containers.doze.:8080", "WEB.containers.doze:8080"),
        ("https://localhost:15432", "localhost:15432"),
    ] {
        assert_eq!(same(a), same(b), "{a} = {b}");
    }
    assert_ne!(
        same("web.containers.doze"),
        same("web.containers.doze:8080")
    );
}

/// Two that listen on one port of their own, a stack's and a shared one, are served on two of this Mac's. Their label has
/// the first: it is never said as if it were this Mac's.
#[test]
fn with_names_off_each_is_at_the_port_it_is_served_on() {
    let of_stack = |stack: &str, block: &str, served: Option<u16>| {
        let mut c = one("postgres:18", &format!("{stack}-{block}"));
        crate::container::tests::stack(&mut c, stack);
        crate::container::tests::block(&mut c, block);
        c.request.labels.insert(PORT_LABEL.into(), "5432".into());
        c.told.port = served;
        c
    };
    let said = |c: &Container| of(c, Here::Ports).map(|a| a.shown);
    let own = of_stack("shop", "db", Some(21_000));
    let shared = of_stack("shared", "postgres-18", Some(28_918));
    assert_eq!(said(&own).as_deref(), Some("localhost:21000"));
    assert_eq!(said(&shared).as_deref(), Some("localhost:28918"));
    let unknown = of_stack("shop", "db", None);
    assert_eq!(said(&unknown), None);
    assert!(unsaid(&unknown, Here::Ports));
    assert_eq!(here("127.0.0.1:28918"), Some(28_918));
    assert_eq!(here("db.shop.doze:5432"), None, "a name says its own");
}

/// A name given before names worked here is at 127.0.0.1, where nothing answers it without a port: its container is said
/// at localhost, whatever the others' names can do, and what gives it an address of its own.
#[test]
fn a_name_from_before_names_worked_here_is_not_said_without_a_port() {
    let mut web = one("nginx:alpine", "web");
    named(&mut web, "web.containers.doze", &[]);
    publish(&mut web, HostPort::Fixed(18480), 80, Protocol::Tcp);
    web.told.at_localhost = true;
    for here in [Here::Ports, Here::Fronted] {
        let a = of(&web, here).unwrap();
        assert_eq!(a.copy, "http://localhost:18480");
        assert_eq!(a.note, Some(names::STARTED_BEFORE));
    }
    assert_eq!(of(&web, Here::Off).unwrap().note, Some(names::NOT_HERE));
    web.request.ports.clear();
    let said = names::nothing_to_open(&web, Here::Fronted, &crate::Invocation::dzc());
    assert!(
        of(&web, Here::Fronted).is_none() && said.contains("started again"),
        "{said}"
    );
}
