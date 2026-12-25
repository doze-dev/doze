#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::container::tests::container;
use doze_runspec::{HostPort, PortMapping, Protocol};

const NOW: u64 = 1_796_374_800_000;
const MB: u64 = 1 << 20;

fn publish(c: &mut Container, host: u16) {
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(host),
        container_port: host,
        protocol: Protocol::Tcp,
    });
}

fn blog(name: &str, phase: ContainerPhase, port: u16, mem: u64) -> Container {
    let mut c = container(name, phase);
    crate::container::tests::compose(&mut c, "blog");
    c.request
        .labels
        .insert(COMPOSE_DIR.into(), "/Users/you/code/blog".into());
    publish(&mut c, port);
    if phase == ContainerPhase::Asleep {
        c.last_memory_bytes = Some(mem);
    } else {
        c.memory_bytes = Some(mem);
    }
    c
}

/// Storyboard app-01: blog (two awake, one asleep), happy_kare on its own, and market's container left to market.
fn day() -> Vec<Container> {
    let mut kare = container("happy_kare", ContainerPhase::Running);
    kare.memory_bytes = Some(9 * MB);
    kare.started_ms = Some(NOW - 2 * 60_000);
    publish(&mut kare, 8080);
    let mut search = container("search", ContainerPhase::Running);
    crate::container::tests::stack(&mut search, "market");
    vec![
        kare,
        blog("blog-web-1", ContainerPhase::Running, 3000, 118 * MB),
        blog("blog-api-1", ContainerPhase::Running, 8081, 60 * MB),
        blog("blog-db-1", ContainerPhase::Asleep, 5432, 64 * MB),
        search,
    ]
}

#[test]
fn a_compose_project_and_a_lone_container_each_read_as_a_stacks_row_does() {
    let got = rows(
        &day(),
        NOW,
        At {
            home: Some("/Users/you"),
            here: Here::Fronted,
        },
    );
    assert_eq!(got.len(), 2, "the stack's container is the stack's");
    let b = &got[0];
    assert_eq!(
        (b.name.as_str(), b.sub.as_str()),
        ("blog", "compose · ~/code/blog")
    );
    assert_eq!(b.running.plain(), "2 awake · 1 asleep");
    assert_eq!(b.running.0[0].tone, Tone::Good);
    assert_eq!(b.memory, "178 MB");
    assert_eq!(b.made_of, "3 containers");
    assert_eq!(
        b.addresses,
        ["localhost:3000", "localhost:8081", "localhost:5432"]
    );
    assert_eq!(b.last, "up 41m");
    assert_eq!(b.mark.glyph, "●");
    let k = &got[1];
    assert_eq!(
        (k.name.as_str(), k.sub.as_str(), k.made_of.as_str()),
        ("happy_kare", "on its own", "nginx")
    );
    assert_eq!(
        (k.running.plain().as_str(), k.memory.as_str()),
        ("awake", "9 MB")
    );
    assert_eq!((k.addresses.len(), k.last.as_str()), (1, "up 2m"));
    assert_eq!(
        counts(&day()).as_deref(),
        Some("4 containers outside stacks · 3 awake")
    );
    assert_eq!(made_of(&day(), "market").as_deref(), Some("1 container"));
    assert_eq!(made_of(&day(), "shop"), None);
}

/// Storyboard app-04: late evening, everything asleep.
#[test]
fn a_project_that_sleeps_says_what_it_held_and_that_use_wakes_it() {
    let all: Vec<Container> = [("blog-web-1", 118), ("blog-api-1", 60)]
        .iter()
        .map(|(name, mb)| blog(name, ContainerPhase::Asleep, 3000, mb * MB))
        .collect();
    let got = rows(
        &all,
        NOW,
        At {
            home: None,
            here: Here::Fronted,
        },
    );
    let b = &got[0];
    assert_eq!(b.running.plain(), ALL_ASLEEP);
    assert_eq!(b.running.0[0].tone, Tone::Cool);
    assert_eq!(b.memory, "0 MB now · 178 MB last time");
    assert_eq!(b.mark.glyph, "·");
    assert_eq!(b.sub, "compose · /Users/you/code/blog");
    assert_eq!(
        counts(&all).as_deref(),
        Some("2 containers outside stacks · none awake")
    );
    assert_eq!(counts(&[]), None);
}

#[test]
fn a_stopped_container_is_not_asleep_and_a_failed_one_is_marked() {
    let mut gone = container("job", ContainerPhase::Exited);
    gone.exit_code = Some(1);
    let got = rows(
        &[gone.clone()],
        NOW,
        At {
            home: None,
            here: Here::Fronted,
        },
    );
    assert_eq!(got[0].running.plain(), "exited (1)");
    assert_eq!((got[0].mark.glyph, got[0].last.as_str()), ("✗", "never up"));
    assert_eq!(got[0].memory, "");
    let mixed = [
        blog("a", ContainerPhase::Asleep, 1, MB),
        blog("b", ContainerPhase::Exited, 2, 0),
    ];
    assert_eq!(
        rows(
            &mixed,
            NOW,
            At {
                home: None,
                here: Here::Fronted
            }
        )[0]
        .running
        .plain(),
        "1 asleep · 1 stopped"
    );
    // A port the engine picks has no fixed address to show.
    let mut any = container("x", ContainerPhase::Running);
    any.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Any,
        container_port: 80,
        protocol: Protocol::Tcp,
    });
    assert!(crate::address::of(&any, Here::Fronted).is_none());
}

/// Storyboard app-02 and app-03: the day-one card and the quiet line.
#[test]
fn an_unused_side_is_one_quiet_line_that_says_what_the_engine_costs() {
    let mut e: EngineView = serde_json::from_value(
        serde_json::json!({"vm": "asleep", "running": 0, "version": "0.1.2"}),
    )
    .unwrap();
    assert_eq!(quiet(Some(&e)), "none yet · the engine is asleep");
    e.daemon_bytes = Some(8_283_750);
    assert_eq!(quiet(Some(&e)), "none yet · the engine is asleep, 7.9 MB");
    assert_eq!(
        day_one(Some(&e)),
        "Any image, with nothing else to install. The engine is asleep and costs 7.9 MB until you run one."
    );
    e.vm = VmPhase::Awake;
    assert_eq!(quiet(Some(&e)), "none yet · the engine is awake");
    assert_eq!(
        quiet(None),
        "none yet · the engine sleeps until you run one"
    );
    assert!(day_one(None).ends_with("The engine sleeps until you run one."));
    assert_eq!(FIRST_COMMAND, first_command(&Invocation::DOZE));
    assert_eq!(
        first_command(&Invocation::DZC),
        "dzc run --rm -p 8080:80 nginx"
    );
}

/// The invitation's address is what the listing will show for the container its command makes: the name it asks
/// for, alone (a web server), with or without the front door held.
#[test]
fn the_invitation_promises_the_address_the_listing_will_show() {
    assert_eq!(
        invite_command(&Invocation::DOZE, Here::Fronted),
        "doze containers run --name nginx nginx"
    );
    assert_eq!(
        invite_command(&Invocation::dzc(), Here::Ports),
        "dzc run --name nginx nginx"
    );
    assert_eq!(
        invite_command(&Invocation::dzc(), Here::Off),
        "dzc run --name nginx -p 8080:80 nginx"
    );
    assert_eq!(
        invite_address(Here::Off).as_deref(),
        Some("localhost:8080"),
        "a name that reaches nothing is never promised"
    );
    for here in [true, false] {
        assert_eq!(
            invite_address(Here::of(true, here)).as_deref(),
            Some("nginx.containers.doze"),
            "fronted {here}"
        );
    }
    assert_eq!(
        crate::names::own("happy_kare"),
        "happy-kare.containers.doze"
    );
}
