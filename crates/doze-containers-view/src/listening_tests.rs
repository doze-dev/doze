#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::container::tests::container;
use doze_containers_proto::control::NameView;
use doze_runspec::{HostPort, PortMapping, Protocol};

fn named(c: &mut Container, host: &str, ports: &[u16], web: Option<u16>) {
    c.names = vec![NameView {
        host: host.into(),
        ports: ports.to_vec(),
        port: web,
        ..NameView::default()
    }];
    c.hostname = Some(host.into());
}

fn publish(c: &mut Container, host: HostPort, inside: u16) {
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: host,
        container_port: inside,
        protocol: Protocol::Tcp,
    });
}

/// An API on its own image: named, its exposed 8081 answered at the name, listening on 8081 and 9229 (an inspector
/// it never exposed).
fn api(phase: ContainerPhase, listening: Option<Vec<u16>>) -> Container {
    let mut c = container("blog-api-1", phase);
    c.image = "blog-api".into();
    named(&mut c, "api.blog.containers.doze", &[8081], None);
    c.listening = listening;
    c
}

fn said(c: &Container, here: Here) -> Vec<String> {
    of(c, here)
        .unwrap_or_default()
        .iter()
        .map(Listen::line)
        .collect()
}

#[test]
fn an_engine_that_does_not_say_shows_nothing_and_nothing_is_guessed() {
    let c = api(ContainerPhase::Running, None);
    assert_eq!(of(&c, Here::Fronted), None);
    assert!(facts(&c, Here::Fronted).is_empty());
}

#[test]
fn only_a_container_that_is_up_or_asleep_has_its_ports_said() {
    for (phase, shown) in [
        (ContainerPhase::Running, true),
        (ContainerPhase::Dozing, true),
        (ContainerPhase::Waking, true),
        (ContainerPhase::Asleep, true),
        (ContainerPhase::Exited, false),
        (ContainerPhase::Created, false),
    ] {
        let c = api(phase, Some(vec![8081]));
        assert_eq!(of(&c, Here::Fronted).is_some(), shown, "{phase:?}");
        assert_eq!(facts(&c, Here::Fronted).is_empty(), !shown, "{phase:?}");
    }
}

#[test]
fn a_port_its_name_answers_on_is_reached_there_and_one_it_never_exposed_says_what_would() {
    let c = api(ContainerPhase::Running, Some(vec![8081, 9229]));
    assert_eq!(
        said(&c, Here::Fronted),
        [
            "Listening on 8081 — reach it at api.blog.containers.doze:8081",
            "Listening on 9229 — not reached from this machine: not exposed (--expose 9229 when you make it)",
        ]
    );
}

#[test]
fn a_port_the_engine_says_the_name_answers_on_is_reached_there_though_the_request_never_named_it() {
    // An engine that listens at the name on the ports it learned reports them among the name's ports.
    let mut c = api(ContainerPhase::Running, Some(vec![3000]));
    named(&mut c, "api.blog.containers.doze", &[3000], None);
    assert_eq!(
        said(&c, Here::Fronted),
        ["Listening on 3000 — reach it at api.blog.containers.doze:3000"]
    );
}

#[test]
fn the_web_port_the_front_door_found_is_reached_by_name_alone_while_something_holds_the_front_door()
{
    let mut c = api(ContainerPhase::Running, Some(vec![3000]));
    named(&mut c, "web.containers.doze", &[], Some(3000));
    assert_eq!(
        said(&c, Here::Fronted),
        ["Listening on 3000 — reach it at http://web.containers.doze"]
    );
    c.names[0].https = true;
    assert_eq!(
        said(&c, Here::Fronted),
        ["Listening on 3000 — reach it at https://web.containers.doze"]
    );
    // With nothing holding the front door, http by name has nowhere to go: the name at the port, once it answers
    // there (published, so the name answers on it too); else nothing.
    assert_eq!(
        said(&c, Here::Ports),
        [
            "Listening on 3000 — not reached now: http by name needs doze's front door (doze's network helper, the Doze app, or a stack that is up)"
        ]
    );
    publish(&mut c, HostPort::Fixed(13000), 3000);
    assert_eq!(
        said(&c, Here::Ports),
        ["Listening on 3000 — reach it at web.containers.doze:3000"]
    );
}

#[test]
fn a_web_servers_80_is_the_front_doors_and_reached_by_name() {
    let mut c = container("happy_kare", ContainerPhase::Running);
    named(&mut c, "happy-kare.containers.doze", &[], None);
    c.listening = Some(vec![80]);
    assert_eq!(
        said(&c, Here::Fronted),
        ["Listening on 80 — reach it at http://happy-kare.containers.doze"]
    );
    assert_eq!(
        said(&c, Here::Ports),
        [
            "Listening on 80 — not reached now: http by name needs doze's front door (doze's network helper, the Doze app, or a stack that is up)"
        ]
    );
    // A port 80 of a container that is no web server stays the front door's, held or not.
    c.image = "busybox".into();
    assert_eq!(
        said(&c, Here::Fronted),
        [
            "Listening on 80 — not reached from this machine: its name's port 80 and 443 are doze's front door"
        ]
    );
    c.image = "nginx".into();
    publish(&mut c, HostPort::Fixed(8080), 80);
    assert_eq!(
        said(&c, Here::Ports),
        ["Listening on 80 — reach it at localhost:8080"]
    );
}

#[test]
fn with_no_name_a_published_port_is_reached_at_localhost_and_another_says_to_publish_it() {
    let mut c = container("loner", ContainerPhase::Running);
    c.image = "busybox".into();
    publish(&mut c, HostPort::Fixed(15432), 5432);
    publish(&mut c, HostPort::Any, 6000);
    c.listening = Some(vec![5432, 6000, 7000]);
    assert_eq!(
        said(&c, Here::Fronted),
        [
            "Listening on 5432 — reach it at localhost:15432",
            "Listening on 6000 — not reached from this machine: no .doze name, not published (-p 6000 when you make it)",
            "Listening on 7000 — not reached from this machine: no .doze name, not published (-p 7000 when you make it)",
        ]
    );
}

#[test]
fn a_stacks_container_is_reached_at_its_stacks_address_on_the_port_it_serves_alone() {
    let mut c = container("mail", ContainerPhase::Running);
    c.image = "axllent/mailpit".into();
    crate::container::tests::stack(&mut c, "post");
    crate::container::tests::block(&mut c, "mail");
    c.request
        .labels
        .insert("dev.doze.port".into(), "8025".into());
    c.listening = Some(vec![1025, 8025]);
    assert_eq!(
        said(&c, Here::Fronted),
        [
            "Listening on 1025 — not reached from this machine: its stack serves another port",
            "Listening on 8025 — reach it at http://mail.post.doze",
        ]
    );
}

#[test]
fn the_page_has_a_row_per_port_copying_where_it_is_reached() {
    let c = api(ContainerPhase::Running, Some(vec![8081, 9229]));
    let rows = facts(&c, Here::Fronted);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (
            rows[0].k,
            rows[0].v.as_str(),
            rows[0].note.as_str(),
            rows[0].copy.as_str(),
            rows[0].mono
        ),
        (
            KEY,
            "8081",
            "reach it at api.blog.containers.doze:8081",
            "api.blog.containers.doze:8081",
            true
        )
    );
    // Nothing to copy where nothing reaches it.
    assert_eq!((rows[1].copy.as_str(), rows[1].mono), ("", false));
}

#[test]
fn asleep_its_ports_are_the_ones_from_before_it_slept() {
    let c = api(ContainerPhase::Asleep, Some(vec![8081]));
    assert_eq!(
        facts(&c, Here::Fronted)[0].note,
        "reach it at api.blog.containers.doze:8081 · before it slept"
    );
}

#[test]
fn a_container_listening_on_nothing_says_so_once() {
    let rows = facts(
        &api(ContainerPhase::Running, Some(Vec::new())),
        Here::Fronted,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].v, "no port");
    assert!(
        rows[0]
            .note
            .starts_with("nothing listens on its interfaces")
    );
}

#[test]
fn many_ports_are_cut_to_the_first_few_and_the_rest_counted() {
    let c = api(ContainerPhase::Running, Some((9000..9011).collect()));
    let rows = facts(&c, Here::Fronted);
    assert_eq!(rows.len(), SHOWN_MOST + 1);
    assert_eq!(rows[SHOWN_MOST].v, "3 more");
}

#[test]
fn the_page_says_its_listening_ports_under_reach_it_after_its_addresses() {
    let c = api(ContainerPhase::Running, Some(vec![9229]));
    let a = crate::page::About {
        containers: &[],
        engine: None,
        volumes: &[],
        images: &[],
        now_ms: 0,
        os: crate::Os::Mac,
        here: Here::Fronted,
        inv: crate::Invocation::DOZE,
        stack_off: false,
    };
    let p = crate::page::page(&c, &a);
    let keys: Vec<&str> = p.reach.iter().map(|f| f.k).collect();
    assert_eq!(keys.first(), Some(&"Address"));
    assert_eq!(keys.last(), Some(&KEY));
}

#[test]
fn a_port_on_loopback_alone_is_listed_in_order_saying_only_the_container_reaches_it() {
    let mut c = api(ContainerPhase::Running, Some(vec![8081]));
    c.loopback_only = Some(vec![5173]);
    assert_eq!(
        said(&c, Here::Fronted),
        [
            "Listening on 5173 inside the container only (127.0.0.1): nothing outside it reaches this. \
             Start the server on 0.0.0.0 (for Vite, --host).",
            "Listening on 8081 — reach it at api.blog.containers.doze:8081",
        ]
    );
    let rows = facts(&c, Here::Fronted);
    assert_eq!((rows[0].v.as_str(), rows[0].copy.as_str()), ("5173", ""));
    assert!(
        rows[0]
            .note
            .starts_with("inside the container only (127.0.0.1)")
    );
}

#[test]
fn a_port_in_both_lists_is_said_once_as_reached() {
    let mut c = api(ContainerPhase::Running, Some(vec![8081]));
    c.loopback_only = Some(vec![8081]);
    assert_eq!(
        said(&c, Here::Fronted),
        ["Listening on 8081 — reach it at api.blog.containers.doze:8081"]
    );
}

#[test]
fn an_engine_that_looked_at_loopback_says_plainly_when_nothing_listens() {
    let mut c = api(ContainerPhase::Running, Some(Vec::new()));
    c.loopback_only = Some(Vec::new());
    let rows = facts(&c, Here::Fronted);
    assert_eq!(
        (rows.len(), rows[0].note.as_str()),
        (1, "nothing listens on it")
    );
    // Its loopback list is the one from before it slept, as the other is.
    c.phase = ContainerPhase::Asleep;
    c.loopback_only = Some(vec![5173]);
    assert!(
        facts(&c, Here::Fronted)[0]
            .note
            .ends_with("(for Vite, --host). · before it slept")
    );
    // Not said once it has ended.
    c.phase = ContainerPhase::Exited;
    assert!(facts(&c, Here::Fronted).is_empty());
}
