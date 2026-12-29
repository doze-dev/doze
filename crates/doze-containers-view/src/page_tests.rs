#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::container::tests::container;
use doze_containers_proto::control::WakeView;
use doze_runspec::{HostPort, PortMapping, Protocol};
use serde_json::json;

const NOW: u64 = 1_796_374_800_000;
const MIN: u64 = 60_000;

/// Blog-db-1, asleep.
fn db() -> Container {
    let mut c = container("blog-db-1", ContainerPhase::Asleep);
    c.image = "postgres:17".into();
    c.created_ms = NOW - 2 * 86_400_000;
    for (k, v) in [
        (container::COMPOSE_PROJECT, "blog"),
        (COMPOSE_SERVICE, "db"),
    ] {
        c.request.labels.insert(k.into(), v.into());
    }
    c.owner = Owner::of(&c.request.labels);
    c.request.network_mode = NetworkMode::Named("blog_default".into());
    c.names = vec![doze_containers_proto::control::NameView {
        host: "db.blog.containers.doze".into(),
        ports: vec![5432],
        ..Default::default()
    }];
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(5432),
        container_port: 5432,
        protocol: Protocol::Tcp,
    });
    c.request.mounts.push(Mount::Volume {
        name: Some("blog_pgdata".into()),
        target: "/var/lib/postgresql/data".into(),
        read_only: false,
        nocopy: false,
        subpath: None,
    });
    c.sleep = Sleep::After(300);
    c.slept_at_ms = Some(NOW - 125 * MIN);
    c.last_memory_bytes = Some(64 << 20);
    c.wakes = 7;
    c.health = Some("healthy".into());
    c.last_wake = Some(WakeView {
        cause: "published port 5432".into(),
        took_ms: 702,
        stages: Vec::new(),
        at_ms: NOW - 200 * MIN,
        client: None,
    });
    c
}

fn about<'a>(
    engine: Option<&'a EngineView>,
    volumes: &'a [VolumeView],
    images: &'a [ImageView],
) -> About<'a> {
    About {
        containers: &[],
        engine,
        volumes,
        images,
        now_ms: NOW,
        os: Os::Mac,
        here: Here::Fronted,
        inv: crate::invocation::Invocation::DOZE,
        stack_off: false,
    }
}

fn said(facts: &[Fact]) -> Vec<(&str, &str, &str)> {
    facts
        .iter()
        .map(|f| (f.k, f.v.as_str(), f.note.as_str()))
        .collect()
}

/// Reach it for blog-db-1: its address, its published port as a mapping, how to connect, then the rest.
fn reached_by_its_name(reach: &[Fact]) {
    assert_eq!(
        said(reach),
        [
            (
                "Address",
                "db.blog.containers.doze:5432",
                "held while asleep: a connection wakes it"
            ),
            (
                "Published",
                "localhost:5432 → 5432",
                "this Mac's port → the container's"
            ),
            (
                "Connect",
                "psql -h db.blog.containers.doze -p 5432 -U postgres",
                ""
            ),
            ("From containers", "db:5432", "on network blog_default"),
            ("Volume", "blog_pgdata → /var/lib/postgresql/data", "2.0 GB"),
        ]
    );
}

#[test]
fn a_sleeping_containers_page_says_how_it_is_reached_and_what_wakes_it() {
    let engine: EngineView = serde_json::from_value(
        json!({"vm": "asleep", "running": 0, "version": "0.1.2", "connect_wakes_in_ms": 702}),
    )
    .unwrap();
    let volumes = [VolumeView {
        name: "blog_pgdata".into(),
        bytes: 2 << 30,
        used_by: vec!["blog-db-1".into()],
        anonymous: false,
        labels: std::collections::BTreeMap::new(),
    }];
    let c = db();
    let image: ImageView = serde_json::from_value(json!({
        "digest": c.image_digest, "references": ["postgres:17"],
        "platform": {"os": "linux", "architecture": "arm64"},
        "unique_bytes": 438u64 << 20, "shared_bytes": 0, "pulled_ms": 1,
    }))
    .unwrap();
    let images = [image];
    let p = page(&c, &about(Some(&engine), &volumes, &images));
    assert_eq!(
        (p.name.as_str(), p.state.as_str(), p.mark.glyph),
        ("blog-db-1", "asleep", "·")
    );
    assert_eq!(
        p.sub,
        "postgres:17 · compose project blog, service db · created 2 days ago"
    );
    assert_eq!(p.verbs, [Verb::Wake, Verb::Stop, Verb::Remove]);
    assert_eq!(Verb::Remove.label(), "Remove…");
    reached_by_its_name(&p.reach);
    assert_eq!(p.card, "Asleep");
    assert_eq!(
        p.sentence,
        "Fell asleep 2h5m ago, after 5m with no connection. A connection to its address wakes it: usually 0.7 s on this Mac."
    );
    assert_eq!(
        said(&p.sleep),
        [
            ("Sleeps", "after 5m idle", ""),
            ("Woken", "7 times since created", ""),
            ("Last woken by", "a connection to :5432, in 702 ms", ""),
        ]
    );
    assert_eq!(
        said(&p.vitals),
        [
            ("Memory", "0 now · 64 MB when it slept", ""),
            ("Image", "postgres:17", "linux/arm64 · 438 MB"),
            ("Health", "healthy at last check", ""),
        ]
    );
    assert_eq!(
        p.shell,
        [Command {
            says: "Opens a shell in it. Running this wakes blog-db-1: usually 0.7 s on this Mac."
                .into(),
            line: "doze containers exec -it blog-db-1 sh".into()
        }]
    );
}

#[test]
fn an_awake_and_a_stopped_container_offer_what_the_engine_can_do() {
    let mut c = db();
    c.phase = ContainerPhase::Running;
    c.memory_bytes = Some(61 << 20);
    c.idle_since_ms = Some(NOW - 48_000);
    let p = page(&c, &about(None, &[], &[]));
    assert_eq!(p.verbs, [Verb::Sleep, Verb::Stop, Verb::Remove]);
    assert_eq!(
        (p.card.as_str(), p.sentence.as_str()),
        ("Awake", "Awake for 41m. Sleeps in 4:12.")
    );
    assert_eq!(p.reach[0].note, "");
    assert_eq!(p.vitals[0].v, "61 MB");
    assert_eq!(p.vitals[2].v, "healthy");
    assert_eq!(p.shell[0].says, "Opens a shell in it.");
    c.connections = Some(2);
    assert_eq!(
        page(&c, &about(None, &[], &[])).sentence,
        "Awake for 41m. 2 connections."
    );
    c.phase = ContainerPhase::Exited;
    c.exit_code = Some(1);
    let p = page(&c, &about(None, &[], &[]));
    assert_eq!(p.verbs, [Verb::Start, Verb::Remove]);
    assert_eq!(
        (p.card.as_str(), p.state.as_str()),
        ("Stopped", "exited (1)")
    );
    assert_eq!(
        p.sentence,
        "It exited with code 1. Nothing wakes a stopped container."
    );
    assert_eq!(p.shell[0].line, "doze containers start blog-db-1");
    let mut stack = container("search", ContainerPhase::Running);
    crate::container::tests::stack(&mut stack, "market");
    stack.hostname = Some("search.market.doze".into());
    let p = page(&stack, &about(None, &[], &[]));
    assert!(p.sub.contains(" · stack market · "));
    assert_eq!(p.reach[0].v, "search.market.doze");
    assert_eq!(p.sleep[0].v, "not by itself");
    // A container on its own that the engine named for its published ports: the name first, then the ports.
    let mut web = container("web", ContainerPhase::Running);
    web.hostname = Some("web.containers.doze".into());
    let p = page(&web, &about(None, &[], &[]));
    assert_eq!(p.reach[0].v, "web.containers.doze");
}

/// Which verbs a page offers, by how the container stands: Sleep now where a connection wakes it again, a stack's too
/// (its stack's daemon is asked); asleep, Wake first; a sleeping container is never said as stopped.
#[test]
fn the_verbs_by_state() {
    let bare = |phase| container("bare", phase);
    let awake = || {
        let mut c = db();
        c.phase = ContainerPhase::Running;
        c
    };
    let mut dozing = awake();
    dozing.phase = ContainerPhase::Dozing;
    let mut stopped = db();
    stopped.phase = ContainerPhase::Exited;
    let table: [(&str, Container, &[Verb]); 7] = [
        (
            "awake, a connection wakes it",
            awake(),
            &[Verb::Sleep, Verb::Stop, Verb::Remove],
        ),
        (
            "dozing, a connection wakes it",
            dozing,
            &[Verb::Sleep, Verb::Stop, Verb::Remove],
        ),
        (
            "awake, nothing reaches it",
            bare(ContainerPhase::Running),
            &[Verb::Stop, Verb::Remove],
        ),
        (
            "waking",
            bare(ContainerPhase::Waking),
            &[Verb::Stop, Verb::Remove],
        ),
        ("asleep", db(), &[Verb::Wake, Verb::Stop, Verb::Remove]),
        ("stopped", stopped, &[Verb::Start, Verb::Remove]),
        (
            "made, never started",
            bare(ContainerPhase::Created),
            &[Verb::Start, Verb::Remove],
        ),
    ];
    for (what, c, want) in table {
        let p = page(&c, &about(None, &[], &[]));
        assert_eq!(p.verbs, want, "{what}");
        assert_eq!(
            can_sleep(&c, Here::Fronted),
            want.contains(&Verb::Sleep),
            "{what}"
        );
        if c.phase == ContainerPhase::Asleep {
            assert_eq!((p.card.as_str(), p.state.as_str()), ("Asleep", "asleep"));
            assert!(!p.sentence.starts_with("It is stopped"), "{}", p.sentence);
        }
    }
    assert_eq!(Verb::Sleep.label(), "Sleep now");
    let said = |c: &Container| sleep_refused(c, Here::Fronted);
    assert_eq!(said(&db()), Some("is asleep already"));
    assert_eq!(
        said(&bare(ContainerPhase::Running)),
        Some("has no address, so nothing would wake it again: Stop it instead")
    );
}

/// A doze stack's container, by how it stands and whether its stack turned it off: Sleep now and Wake as one of its
/// own (its stack's daemon is asked), Turn off where Stop would be, Turn on where Start would be, and once off only
/// Turn on and Remove…, said as off. Off is the stack's word only: a container of the person's own is never off.
#[test]
fn a_stacks_container_turns_off_and_on_where_one_of_its_own_stops_and_starts() {
    use ContainerPhase::{Asleep, Created, Exited, Running, Waking};
    use Verb::{Remove, Sleep, Start, Stop, TurnOff, TurnOn, Wake};
    let stacks = |phase| {
        let mut c = db();
        c.phase = phase;
        c.request.labels.clear();
        crate::container::tests::stack(&mut c, "market");
        crate::container::tests::block(&mut c, "db");
        c
    };
    let bare = |phase| {
        let mut c = container("bare", phase);
        crate::container::tests::stack(&mut c, "market");
        c
    };
    let own = |phase| {
        let mut c = db();
        c.phase = phase;
        c
    };
    let table: [(&str, Container, bool, &[Verb]); 13] = [
        ("awake", stacks(Running), false, &[Sleep, TurnOff, Remove]),
        ("asleep", stacks(Asleep), false, &[Wake, TurnOff, Remove]),
        ("waking", stacks(Waking), false, &[TurnOff, Remove]),
        (
            "nothing reaches it",
            bare(Running),
            false,
            &[TurnOff, Remove],
        ),
        ("stopped", stacks(Exited), false, &[TurnOn, Remove]),
        ("made", stacks(Created), false, &[TurnOn, Remove]),
        ("off (asleep)", stacks(Asleep), true, &[TurnOn, Remove]),
        ("off (stopped)", stacks(Exited), true, &[TurnOn, Remove]),
        (
            "its own, awake",
            own(Running),
            false,
            &[Sleep, Stop, Remove],
        ),
        ("its own, asleep", own(Asleep), false, &[Wake, Stop, Remove]),
        ("its own, stopped", own(Exited), false, &[Start, Remove]),
        (
            "its own: never off",
            own(Asleep),
            true,
            &[Wake, Stop, Remove],
        ),
        ("its own, made", own(Created), false, &[Start, Remove]),
    ];
    for (what, c, off, want) in table {
        let a = About {
            stack_off: off,
            ..about(None, &[], &[])
        };
        let p = page(&c, &a);
        assert_eq!(p.verbs, want, "{what}");
        let said_off = off && c.owner.stack().is_some();
        assert_eq!(p.state == "off", said_off, "{what}: {}", p.state);
        assert_eq!(p.card == "Off", said_off, "{what}: {}", p.card);
    }
    assert_eq!((TurnOff.label(), TurnOn.label()), ("Turn off", "Turn on"));
}

/// An off page says who turned it off and how it comes back, and no longer that a connection wakes it.
#[test]
fn an_off_page_says_its_stack_turned_it_off() {
    let mut c = db();
    c.request.labels.clear();
    crate::container::tests::stack(&mut c, "market");
    crate::container::tests::block(&mut c, "db");
    assert_eq!(
        c.phase,
        ContainerPhase::Asleep,
        "the engine keeps an off one asleep"
    );
    let p = page(
        &c,
        &About {
            stack_off: true,
            ..about(None, &[], &[])
        },
    );
    assert_eq!(
        p.sentence,
        "Its stack market turned it off: nothing wakes it until it is turned on, here or with doze on db."
    );
    assert!(
        p.reach.iter().all(|f| !f.note.contains("wakes it")),
        "off: no connection wakes it, whatever its address: {:?}",
        p.reach
    );
    // Its block's sleep rule applies once it is on again, and says so.
    let sleeps = p.sleep.iter().find(|f| f.k == "Sleeps").unwrap();
    assert_eq!(sleeps.v, "once on, after 5m idle");
}

/// A container that failed is started again only as often as its rule says, and its page does not promise more.
#[test]
fn a_page_says_when_the_tries_are_used_up() {
    let mut c = container("api", ContainerPhase::Exited);
    c.exit_code = Some(7);
    c.request.restart = RestartPolicy::OnFailure { max_retries: 3 };
    let said = |c: &Container| page(c, &about(None, &[], &[])).sentence;
    c.failures = 2;
    assert!(
        said(&c).contains(
            "failed 2 times in the last minute and starts again by itself, at most 3 times"
        )
    );
    c.failures = 4;
    let over = "It failed 4 times and is not started again (--restart on-failure:3).";
    assert!(said(&c).ends_with(over), "{}", said(&c));
    // Long over, the engine no longer says how often.
    c.failures = 0;
    assert!(!said(&c).contains("again"), "{}", said(&c));
}
