#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::docker::tests::docker;
use doze_containers_proto::control::{Sleep, WakeView};
use doze_runspec::{ContainerRequest, PortMapping, Protocol};

const NOW: u64 = 1_796_374_800_000;

/// A container in `phase`, started 41 minutes before [`NOW`].
pub(crate) fn container(name: &str, phase: ContainerPhase) -> Container {
    Container::from(doze_containers_proto::control::ContainerView {
        owner: Default::default(),
        id: format!("{name:0<64}"),
        name: name.to_owned(),
        image: "nginx".into(),
        image_digest: format!("sha256:{}", "ab".repeat(32)).parse().unwrap(),
        phase,
        exit_code: None,
        health: None,
        stack: None,
        hostname: None,
        names: Vec::new(),
        created_ms: NOW - 86_400_000,
        started_ms: Some(NOW - 41 * 60_000),
        request: ContainerRequest::default(),
        sleep: Sleep::Default,
        slept_at_ms: None,
        last_memory_bytes: None,
        wakes: 0,
        memory_bytes: None,
        last_wake: None,
        idle_since_ms: None,
        connections: None,
        waking_for: None,
        stopped_by: None,
        finished_ms: None,
        killed_after_secs: None,
        oom: None,
        listening: None,
        loopback_only: None,
        ready: None,
    })
}

fn publish(c: &mut Container, host: u16, inside: u16) {
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(host),
        container_port: inside,
        protocol: Protocol::Tcp,
    });
}

fn engine(vm: VmPhase) -> EngineView {
    EngineView {
        seq: None,
        vm,
        step: None,
        problem: None,
        footprint_bytes: 0,
        running: 0,
        sleeps_at_ms: None,
        version: "0.1.0".into(),
        wakes_in_ms: Some(410),
        warm_bytes: None,
        last_reclaim: None,
        since_ms: None,
        last_wake: None,
        needs_you: Vec::new(),
        daemon_bytes: None,
        connect_wakes_in_ms: None,
        warm_secs: None,
        slept_because: None,
    }
}

/// A container's readiness is in its word, its mark and its reason, on every surface: waking until it is ready (as its
/// stack says), awake then, and marked with why when it was not ready in time. An engine that says nothing of it reads
/// as before, and readiness left on one that does not run says nothing.
#[test]
fn readiness_is_said_in_the_word_the_mark_and_the_reason() {
    use doze_containers_proto::control::{ReadyState, ReadyView};
    let with = |phase, state| {
        let mut c = container("pg", phase);
        c.ready = Some(ReadyView {
            state,
            probe: "port 5432".into(),
            within_ms: 60_000,
            took_ms: None,
            why: (state == ReadyState::NotReady)
                .then(|| "not ready within 60 s: port 5432 does not listen".into()),
            setting_up: false,
        });
        c
    };
    let said = |c: &Container| {
        (
            state(c),
            mark(c).glyph,
            crate::list::reason(c, None, c.created_ms),
        )
    };
    let running = |s| with(ContainerPhase::Running, s);
    assert_eq!(
        said(&running(ReadyState::Starting)),
        ("waking", "◌", Some("waiting for port 5432".into()))
    );
    let before = said(&container("pg", ContainerPhase::Running));
    assert_eq!((before.0, before.1), ("awake", "●"));
    assert_eq!(said(&running(ReadyState::Ready)), before);
    assert_eq!(
        said(&running(ReadyState::NotReady)),
        (
            "awake",
            "!",
            Some("not ready within 60 s: port 5432 does not listen".into())
        )
    );
    for s in [ReadyState::Starting, ReadyState::NotReady] {
        assert_eq!(said(&with(ContainerPhase::Asleep, s)).0, "asleep");
        assert_eq!(said(&with(ContainerPhase::Exited, s)).0, "exited");
    }
}

/// Its `ready` command is said, and why it did not pass, without the passwords in them.
#[test]
fn a_ready_command_is_said_without_its_password() {
    use doze_containers_proto::control::{ReadyState, ReadyView};
    let command = "/bin/sh -c PGPASSWORD=s3cret pg_isready && mysqladmin ping -ps3cret";
    let mask = crate::secrets::MASK;
    let hidden = format!("/bin/sh -c PGPASSWORD={mask} pg_isready && mysqladmin ping -p{mask}");
    for (state, why) in [
        (ReadyState::Starting, None),
        (
            ReadyState::NotReady,
            Some(format!("not ready within 60 s: {command} exited with 1")),
        ),
    ] {
        let mut c = container("db", ContainerPhase::Running);
        c.ready = Some(ReadyView {
            state,
            probe: format!("exec {command}"),
            within_ms: 60_000,
            took_ms: None,
            why,
            setting_up: false,
        });
        let said = crate::list::reason(&c, None, c.created_ms).unwrap();
        assert!(said.contains(&hidden) && !said.contains("s3cret"), "{said}");
    }
}

fn pg_asleep() -> Container {
    let mut pg = container("pg", ContainerPhase::Asleep);
    pg.image = "postgres:17".into();
    pg.slept_at_ms = Some(NOW - 125 * 60_000);
    pg.last_memory_bytes = Some(64 << 20);
    pg.sleep = Sleep::After(300);
    publish(&mut pg, 5432, 5432);
    pg
}

fn plain(lines: &[Line]) -> Vec<String> {
    lines.iter().map(Line::plain).collect()
}

fn under_of<'a>(
    e: Option<&'a EngineView>,
    d: Option<&'a Docker>,
    hidden: usize,
    os: Os,
) -> Under<'a> {
    Under {
        engine: e,
        docker: d,
        hidden,
        failed: 0,
        now_ms: NOW,
        os,
        inv: &Invocation::DZC,
    }
}

/// Board cli-05: the three rows, cell by cell.
#[test]
fn the_list_rows_read_as_the_board_draws_them() {
    let mut kare = container("happy_kare", ContainerPhase::Running);
    kare.started_ms = Some(NOW - 2 * 60_000);
    kare.memory_bytes = Some(9_856_614);
    publish(&mut kare, 8080, 80);
    let mut web = container("shop-web-1", ContainerPhase::Running);
    web.image = "node:22-alpine".into();
    crate::container::tests::stack(&mut web, "shop");
    web.memory_bytes = Some(118 << 20);
    web.hostname = Some("web.shop.doze".into());
    publish(&mut web, 3000, 3000);
    let mut pg = pg_asleep();
    pg.hostname = Some("pg.containers.doze".into());
    // happy_kare is no DNS label: it has no name, and is reached by its published port.
    let (items, hidden) = listed(vec![web, pg, kare], false);
    assert_eq!(hidden, 0);
    let rows: Vec<Vec<String>> = items
        .iter()
        .map(|c| {
            Row::of(c, NOW, Here::Fronted)
                .cells()
                .iter()
                .map(Line::plain)
                .collect()
        })
        .collect();
    assert_eq!(
        rows,
        [
            [
                "●",
                "happy_kare",
                "awake",
                "nginx",
                "localhost:8080",
                "9 MB",
                "2m",
                "-"
            ],
            [
                "·",
                "pg",
                "asleep",
                "postgres:17",
                "pg.containers.doze:5432",
                "[64 MB]",
                "2h5m",
                "-"
            ],
            [
                "●",
                "shop-web-1",
                "awake",
                "node:22-alpine",
                "web.shop.doze",
                "118 MB",
                "41m",
                "shop · stack"
            ],
        ]
    );
    // The marks and the state words take doze-display's tones, as a module's do.
    let pg = Row::of(&items[1], NOW, Here::Fronted);
    assert_eq!(
        (pg.mark.tone, pg.tone, pg.memory.tone()),
        (Tone::Dim, Tone::Dim, Tone::Dim)
    );
    assert_eq!(Row::of(&items[0], NOW, Here::Fronted).tone, Tone::Good);
}

#[test]
fn every_phase_has_its_word_mark_and_dockers_word() {
    let cases = [
        (ContainerPhase::Created, "created", "○", "created"),
        (ContainerPhase::Running, "awake", "●", "running"),
        (ContainerPhase::Dozing, "dozing", "◐", "running"),
        (ContainerPhase::Asleep, "asleep", "·", "running"),
        (ContainerPhase::Waking, "waking", "◌", "running"),
        (ContainerPhase::Exited, "exited", "○", "exited"),
    ];
    for (phase, word, glyph, docker) in cases {
        let c = container("x", phase);
        assert_eq!(state_word(phase), word);
        assert_eq!(mark(&c).glyph, glyph, "{word}");
        assert_eq!(docker_state(phase), docker, "{word}");
    }
    let mut failed = container("cron", ContainerPhase::Exited);
    failed.exit_code = Some(1);
    assert_eq!(mark(&failed), Mark::CROSS);
    assert_eq!(Row::of(&failed, NOW, Here::Fronted).state, "exited (1)");
    assert!(is_awake(&container("d", ContainerPhase::Dozing)));
    assert!(!is_awake(&container("a", ContainerPhase::Asleep)));
}

/// The address column holds addresses (docs/addresses.md): the `.doze` name, in a stack or not, else the
/// published host port; never a mapping, never a port the engine picked.
#[test]
fn the_address_is_the_name_when_there_is_one_and_never_a_mapping() {
    let address = |c: &Container| Row::of(c, NOW, Here::Fronted).address;
    let mut c = container("web", ContainerPhase::Running);
    assert_eq!(address(&c), "-");
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Any,
        container_port: 443,
        protocol: Protocol::Tcp,
    });
    assert_eq!(address(&c), "-", "a port the engine picked is no address");
    publish(&mut c, 8080, 80);
    assert_eq!(address(&c), "localhost:8080");
    c.hostname = Some("web.containers.doze".into());
    assert_eq!(address(&c), "web.containers.doze");
    c.hostname = Some("web.shop.doze".into());
    crate::container::tests::stack(&mut c, "shop");
    assert_eq!(address(&c), "web.shop.doze");
}

#[test]
fn memory_is_now_for_what_runs_and_in_brackets_for_what_sleeps() {
    let mut c = container("x", ContainerPhase::Running);
    assert_eq!(Memory::of(&c).text(), "-");
    c.memory_bytes = Some(61 << 20);
    c.last_memory_bytes = Some(64 << 20);
    assert_eq!(Memory::of(&c).text(), "61 MB");
    c.phase = ContainerPhase::Dozing;
    assert_eq!(Memory::of(&c).text(), "61 MB");
    c.phase = ContainerPhase::Asleep;
    assert_eq!(Memory::of(&c).text(), "[64 MB]");
    assert_eq!(
        Memory::of(&c).words(),
        "64 MB when it slept",
        "the app says what the bracket is"
    );
    c.phase = ContainerPhase::Running;
    assert_eq!(Memory::of(&c).words(), "61 MB");
    c.phase = ContainerPhase::Exited;
    assert_eq!(Memory::of(&c).words(), "-");
    assert_eq!(Memory::of(&c), Memory::Unknown);
}

/// Boards cli-05 and docker-02: the counts, and the stopped ones left out.
#[test]
fn the_counts_always_say_how_many_are_awake() {
    let awake = container("a", ContainerPhase::Running);
    let mut stopped = container("cron", ContainerPhase::Exited);
    stopped.exit_code = Some(0);
    let (items, hidden) = listed(vec![awake.clone(), pg_asleep(), stopped, awake], false);
    let e = engine(VmPhase::Awake);
    assert_eq!(
        plain(&under(&items, &under_of(Some(&e), None, hidden, Os::Mac))),
        [
            "3 containers · 2 awake · 1 asleep",
            "1 stopped container not shown: dzc -a",
        ]
    );
    let all = [container("a", ContainerPhase::Running)];
    assert_eq!(
        plain(&under(&all, &under_of(Some(&e), None, 0, Os::Mac))),
        ["1 container · 1 awake"]
    );
}

/// Board cli-07: everything asleep, what the engine costs, and what wakes it.
#[test]
fn everything_asleep_says_what_is_still_held() {
    let mut e = engine(VmPhase::Asleep);
    e.daemon_bytes = Some(8_283_750);
    e.connect_wakes_in_ms = Some(700);
    let items = [pg_asleep()];
    assert_eq!(
        plain(&under(&items, &under_of(Some(&e), None, 0, Os::Mac))),
        [
            "1 container · 0 awake · 1 asleep",
            "engine · asleep · 7.9 MB · port 5432 is still held: a connection wakes pg (usually 0.7 s)",
        ]
    );
    // An engine that reports neither figure says what it can.
    let bare = engine(VmPhase::Asleep);
    assert_eq!(
        under(&items, &under_of(Some(&bare), None, 0, Os::Mac))[1].plain(),
        "engine · asleep · port 5432 is still held: a connection wakes pg"
    );
    let mut redis = pg_asleep();
    redis.name = "redis".into();
    let two = [pg_asleep(), redis];
    assert!(
        under(&two, &under_of(Some(&bare), None, 0, Os::Mac))[1]
            .plain()
            .ends_with("2 ports are still held: a connection wakes its container")
    );
}

/// Board cli-08: the wake that just happened, under the list; a minute later it is not said.
#[test]
fn a_fresh_wake_is_said_under_the_list() {
    let mut pg = pg_asleep();
    pg.phase = ContainerPhase::Running;
    // The VM slept too: the wake's stages carry the engine's part and the container's, and the engine keeps the
    // same wait as its own last wake.
    let stages = vec![
        ("engine".to_owned(), 431),
        ("kernel booted, agent ready".to_owned(), 431),
        ("container".to_owned(), 271),
        ("process started".to_owned(), 271),
    ];
    let mut e = engine(VmPhase::Awake);
    e.last_wake = Some(WakeView {
        cause: format!("published port 5432 of {}", &pg.id[..12]),
        took_ms: 702,
        stages: stages.clone(),
        at_ms: NOW - 3000,
        client: None,
    });
    pg.last_wake = Some(WakeView {
        cause: "published port 5432".into(),
        took_ms: 702,
        stages,
        at_ms: NOW - 3000,
        client: None,
    });
    let items = [pg];
    assert_eq!(
        plain(&under(&items, &under_of(Some(&e), None, 0, Os::Mac))),
        [
            "1 container · 1 awake",
            "last   woke in 702 ms for a connection to :5432 · engine 431 ms, pg 271 ms",
            "pg sleeps again after 5m idle",
        ]
    );
    let mut later = under_of(Some(&e), None, 0, Os::Mac);
    later.now_ms = NOW + 120_000;
    assert_eq!(under(&items, &later).len(), 1);
}

/// Boards cli-01 and cli-02: an empty list says the engine's state and what to do next.
#[test]
fn an_empty_list_says_the_engine_and_the_next_step() {
    let e = engine(VmPhase::Asleep);
    let d = docker();
    assert_eq!(
        plain(&under(&[], &under_of(Some(&e), Some(&d), 0, Os::Mac))),
        [
            "0 containers · engine · asleep",
            "Next: dzc run --rm -p 8080:80 nginx",
            "      Docker's CLI works too: eval \"$(dzc shell-init)\"",
        ]
    );
    let awake = engine(VmPhase::Awake);
    let mut pointed = docker();
    pointed.env_host = Some(pointed.host.clone());
    assert_eq!(
        plain(&under(
            &[],
            &under_of(Some(&awake), Some(&pointed), 0, Os::Linux)
        )),
        [
            "0 containers · engine ● awake (Linux runs containers directly: no VM, nothing to wake)",
            "Next: dzc run --rm -p 8080:80 nginx",
        ]
    );
}

#[test]
fn groups_are_on_their_own_then_compose_projects_and_stacks() {
    let own = container("happy_kare", ContainerPhase::Running);
    let mut blog = container("blog-db-1", ContainerPhase::Running);
    crate::container::tests::stack(&mut blog, "blog");
    crate::container::tests::compose(&mut blog, "blog");
    let mut shop = container("web", ContainerPhase::Running);
    crate::container::tests::stack(&mut shop, "shop");
    let all = [shop, blog, own];
    let got: Vec<(String, Vec<&str>)> = groups(&all)
        .into_iter()
        .map(|(k, cs)| {
            let kind = match &k {
                GroupKind::OnTheirOwn => "own",
                GroupKind::Compose(_) => "compose",
                GroupKind::Stack(_) => "stack",
            };
            (
                format!("{kind}:{}", k.label()),
                cs.iter().map(|c| c.name.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("own:on their own".to_owned(), vec!["happy_kare"]),
            ("compose:blog".to_owned(), vec!["blog-db-1"]),
            ("stack:shop".to_owned(), vec!["web"]),
        ]
    );
}

/// The PROJECT cell says what a container is part of, as the live view's headings do: a doze stack and a Compose
/// project are told apart (a Compose container also carries its project as its stack), one on its own is `-`.
#[test]
fn the_project_cell_tells_a_stack_from_a_compose_project() {
    let own = container("happy_kare", ContainerPhase::Running);
    let mut blog = container("blog-db-1", ContainerPhase::Running);
    crate::container::tests::stack(&mut blog, "blog");
    crate::container::tests::compose(&mut blog, "blog");
    let mut mail = container("post-mail", ContainerPhase::Asleep);
    crate::container::tests::stack(&mut mail, "post");
    let cell = |c: &Container| Row::of(c, NOW, Here::Fronted).cells()[7].plain();
    assert_eq!(cell(&own), "-");
    assert_eq!(cell(&blog), "blog · compose");
    assert_eq!(cell(&mail), "post · stack");
}

/// Makes `c` a container of the doze stack `stack`, as the stack daemon labels it and the engine then says it.
pub(crate) fn stack(c: &mut Container, stack: &str) {
    use doze_containers_proto::labels;
    c.request.labels.insert(labels::STACK.into(), stack.into());
    c.owner = doze_containers_proto::control::Owner::of(&c.request.labels);
}

/// Makes `c` a container of the Compose project `project`, as Compose labels it and the engine then says it.
pub(crate) fn compose(c: &mut Container, project: &str) {
    use doze_containers_proto::labels;
    c.request.labels.remove(labels::STACK);
    c.request
        .labels
        .insert(labels::COMPOSE_PROJECT.into(), project.into());
    c.owner = doze_containers_proto::control::Owner::of(&c.request.labels);
}

/// Gives `c` the block of its stack's `doze.hcl` it was made from.
pub(crate) fn block(c: &mut Container, block: &str) {
    use doze_containers_proto::labels;
    c.request.labels.insert(labels::BLOCK.into(), block.into());
    c.owner = doze_containers_proto::control::Owner::of(&c.request.labels);
}
