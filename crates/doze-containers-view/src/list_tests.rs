#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::container::tests::container;
use doze_runspec::{HostPort, PortMapping, Protocol};

const NOW: u64 = 1_796_374_800_000;
const MB: u64 = 1 << 20;

fn publish(mut c: Container, host: u16) -> Container {
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(host),
        container_port: host,
        protocol: Protocol::Tcp,
    });
    c
}

fn engine(vm: VmPhase) -> EngineView {
    serde_json::from_value(serde_json::json!({
        "vm": serde_json::to_value(vm).unwrap(), "running": 0, "version": "0.1.2"
    }))
    .unwrap()
}

/// Storyboard app-06.
fn tab() -> Vec<Container> {
    let blog = |name: &str, phase, port, mem: u64| {
        let mut c = publish(container(name, phase), port);
        crate::container::tests::compose(&mut c, "blog");
        c.request
            .labels
            .insert(COMPOSE_DIR.into(), "/Users/you/code/blog".into());
        if phase == ContainerPhase::Asleep {
            c.last_memory_bytes = Some(mem);
        } else {
            c.memory_bytes = Some(mem);
        }
        c
    };
    let mut search = container("search", ContainerPhase::Running);
    crate::container::tests::stack(&mut search, "market");
    search.hostname = Some("search.market.doze".into());
    search.memory_bytes = Some(9 * MB);
    search.sleep = Sleep::After(300);
    search.idle_since_ms = Some(NOW - 48_000);
    let mut kare = publish(container("happy_kare", ContainerPhase::Running), 8080);
    kare.memory_bytes = Some(9 * MB);
    let mut old = container("old_job", ContainerPhase::Exited);
    old.exit_code = Some(0);
    vec![
        kare,
        blog("blog-web-1", ContainerPhase::Running, 3000, 118 * MB),
        blog("blog-db-1", ContainerPhase::Asleep, 5432, 64 * MB),
        blog("blog-api-1", ContainerPhase::Running, 8081, 60 * MB),
        search,
        old,
    ]
}

/// The person's home, with the front door held.
const AT_HOME: crate::home::At<'static> = crate::home::At {
    home: Some("/Users/you"),
    here: Here::Fronted,
};

#[test]
fn the_tab_groups_projects_then_stacks_then_the_rest_and_says_why_each_is_so() {
    let got = groups(&tab(), None, false, NOW, AT_HOME);
    let heads: Vec<(&str, &str)> = got
        .iter()
        .map(|g| (g.title.as_str(), g.sub.as_str()))
        .collect();
    assert_eq!(
        heads,
        [
            ("blog", "compose · ~/code/blog"),
            ("market", "a stack · also on its own tab"),
            ("On their own", "")
        ]
    );
    let blog: Vec<(&str, &str, Option<&str>, String, bool)> = got[0]
        .rows
        .iter()
        .map(|r| {
            (
                r.row.name.as_str(),
                r.row.address.as_str(),
                r.reason.as_deref(),
                r.row.memory.text(),
                r.on,
            )
        })
        .collect();
    assert_eq!(
        blog,
        [
            ("blog-api-1", "localhost:8081", None, "60 MB".into(), true),
            (
                "blog-db-1",
                "localhost:5432",
                Some("wakes on a connection"),
                "[64 MB]".into(),
                true
            ),
            ("blog-web-1", "localhost:3000", None, "118 MB".into(), true),
        ]
    );
    let search = &got[1].rows[0];
    assert_eq!(search.row.address, "search.market.doze");
    assert_eq!(search.reason.as_deref(), Some("sleeps in 4:12"));
    assert_eq!(got[2].rows.len(), 1, "a stopped container is left out");
    assert_eq!(
        summary(&tab()).plain(),
        "4 awake · 1 asleep · 1 stopped · 196 MB"
    );
    let all = groups(
        &tab(),
        None,
        true,
        NOW,
        crate::home::At {
            home: None,
            here: Here::Fronted,
        },
    );
    assert_eq!(all[2].rows.len(), 2);
    assert!(!all[2].rows[1].on, "a stopped container's switch is off");
    assert_eq!(all[2].rows[1].reason, None, "it ended well: nothing to add");
    let mut failed = container("job", ContainerPhase::Exited);
    failed.exit_code = Some(1);
    assert_eq!(reason(&failed, None, NOW).as_deref(), Some("exit code 1"));
    failed.phase = ContainerPhase::Created;
    assert_eq!(reason(&failed, None, NOW).as_deref(), Some("never started"));
}

#[test]
fn a_countdown_is_said_only_from_what_the_engine_sends() {
    let mut c = container("pg", ContainerPhase::Running);
    assert_eq!(reason(&c, None, NOW), None, "no rule of its own: nothing");
    c.sleep = Sleep::After(300);
    assert_eq!(
        reason(&c, None, NOW).as_deref(),
        Some("sleeps after 5m idle")
    );
    c.idle_since_ms = Some(NOW - 299_000);
    assert_eq!(reason(&c, None, NOW).as_deref(), Some("sleeps in 0:01"));
    c.idle_since_ms = Some(NOW - 400_000);
    assert_eq!(reason(&c, None, NOW).as_deref(), Some("sleeps in 0:00"));
    c.connections = Some(0);
    assert_eq!(reason(&c, None, NOW).as_deref(), Some("sleeps in 0:00"));
    c.connections = Some(1);
    assert_eq!(reason(&c, None, NOW).as_deref(), Some("1 connection"));
    c.connections = Some(2);
    assert_eq!(reason(&c, None, NOW).as_deref(), Some("2 connections"));
    c.phase = ContainerPhase::Dozing;
    assert_eq!(
        reason(&c, None, NOW).as_deref(),
        Some("frozen · wakes at once")
    );
}

/// Storyboard moves-08: a tile says why it will not answer.
#[test]
fn a_sleeping_container_says_what_wakes_it_or_that_nothing_can() {
    let c = container("job", ContainerPhase::Asleep);
    assert_eq!(reason(&c, None, NOW).as_deref(), Some("wakes on use"));
    let pg = publish(c, 5432);
    assert_eq!(
        reason(&pg, Some(&engine(VmPhase::Asleep)), NOW).as_deref(),
        Some("wakes on a connection")
    );
    assert_eq!(
        reason(&pg, Some(&engine(VmPhase::Failed)), NOW).as_deref(),
        Some("cannot wake: the engine is down")
    );
    let two = publish(pg, 5433);
    assert_eq!(
        groups(
            &[two],
            None,
            false,
            NOW,
            crate::home::At {
                home: None,
                here: Here::Fronted
            }
        )[0]
        .rows[0]
            .row
            .address,
        "localhost:5432 +1"
    );
}

/// Board moves-01 and moves-07: what the engine now sends beside a state word.
#[test]
fn a_row_says_what_a_wake_is_for_the_wake_just_done_and_who_stopped_it() {
    let now = 50_000_000;
    let mut c = container("blog-db-1", ContainerPhase::Waking);
    c.waking_for = Some("published port 5432".into());
    assert_eq!(
        reason(&c, None, now).as_deref(),
        Some("a connection is waiting")
    );
    c.phase = ContainerPhase::Running;
    c.connections = Some(1);
    c.last_wake = Some(doze_containers_proto::control::WakeView {
        cause: "published port 5432".into(),
        took_ms: 702,
        stages: Vec::new(),
        at_ms: now - 1_000,
        client: None,
    });
    assert_eq!(
        reason(&c, None, now).as_deref(),
        Some("woken by a connection · 702 ms")
    );
    assert_eq!(
        reason(&c, None, now + crate::wake::JUST_WOKE_MS).as_deref(),
        Some("1 connection"),
        "then the present"
    );
    let mut gone = container("happy_kare", ContainerPhase::Exited);
    gone.exit_code = Some(0);
    assert_eq!(reason(&gone, None, now), None);
    gone.stopped_by = Some("app".into());
    assert_eq!(reason(&gone, None, now).as_deref(), Some("by the app"));
}

#[test]
fn each_container_counts_under_one_status_and_the_empty_ones_go() {
    let with = |phase, code: Option<i32>, by: Option<&str>| {
        let mut c = container("c", phase);
        c.exit_code = code;
        c.stopped_by = by.map(str::to_owned);
        c
    };
    let table = [
        (with(ContainerPhase::Running, None, None), Status::Awake),
        (with(ContainerPhase::Waking, None, None), Status::Awake),
        (with(ContainerPhase::Asleep, None, None), Status::Asleep),
        (with(ContainerPhase::Dozing, None, None), Status::Asleep),
        (with(ContainerPhase::Created, None, None), Status::Stopped),
        (with(ContainerPhase::Exited, None, None), Status::Stopped),
        (with(ContainerPhase::Exited, Some(0), None), Status::Stopped),
        (
            with(ContainerPhase::Exited, Some(143), None),
            Status::Stopped,
        ),
        (
            with(ContainerPhase::Exited, Some(130), None),
            Status::Stopped,
        ),
        (
            with(ContainerPhase::Exited, Some(1), Some("docker stop")),
            Status::Stopped,
        ),
        (with(ContainerPhase::Exited, Some(1), None), Status::Failed),
        (
            with(ContainerPhase::Exited, Some(137), None),
            Status::Failed,
        ),
        (
            with(ContainerPhase::Exited, Some(139), None),
            Status::Failed,
        ),
    ];
    for (c, want) in &table {
        assert_eq!(Status::of(c), *want, "{:?} {:?}", c.phase, c.exit_code);
        assert_eq!(
            want.stopped(),
            matches!(want, Status::Stopped | Status::Failed)
        );
    }
    let items: Vec<Container> = table.iter().map(|(c, _)| c.clone()).collect();
    assert_eq!(
        statuses(&items),
        [
            (Status::Awake, 2),
            (Status::Asleep, 2),
            (Status::Stopped, 6),
            (Status::Failed, 3)
        ]
    );
    assert_eq!(
        statuses(&items[..2]),
        [(Status::Awake, 2)],
        "the empty ones go"
    );
    let words: Vec<&str> = Status::ALL.iter().map(|s| s.word()).collect();
    assert_eq!(words, ["Awake", "Asleep", "Stopped", "Failed"]);
}

#[test]
fn a_running_container_whose_server_is_on_loopback_alone_says_so_in_its_row() {
    let mut c = container("vite", ContainerPhase::Running);
    c.sleep = Sleep::After(120);
    c.listening = Some(Vec::new());
    c.loopback_only = Some(vec![5173]);
    assert_eq!(
        reason(&c, None, NOW).as_deref(),
        Some("listens on loopback only")
    );
    // A connection is still said first; a port outside loopback means it is reached, and the rule is said.
    c.connections = Some(1);
    assert_eq!(reason(&c, None, NOW).as_deref(), Some("1 connection"));
    c.connections = None;
    c.listening = Some(vec![8080]);
    assert_eq!(
        reason(&c, None, NOW).as_deref(),
        Some("sleeps after 2m idle")
    );
}

/// How a stopped container ended, against what it reads (its word, the reason beside it, its mark) and what it counts
/// as: a stop someone asked for is stopped even when its process ignored the stop signal and the engine ended it with
/// SIGKILL after the grace (`killed_after_secs`, the engine's one record of that); a crash, out of memory and a kill
/// nobody asked for stay failed.
#[test]
fn each_way_a_container_ends_reads_and_counts_as_the_table_says() {
    struct Ended {
        code: i32,
        oom: Option<bool>,
        by: Option<&'static str>,
        forced: Option<u32>,
    }
    let ended = |e: &Ended| {
        let mut c = container("cron", ContainerPhase::Exited);
        c.exit_code = Some(e.code);
        c.oom = e.oom;
        c.stopped_by = e.by.map(str::to_owned);
        c.killed_after_secs = e.forced;
        c
    };
    let e = |code, oom, by, forced| Ended {
        code,
        oom,
        by,
        forced,
    };
    #[rustfmt::skip]
    let table = [
        // How it ended                                    word       reason beside it                                          status           cross
        (e(0, None, None, None),                          "exited",  None,                                                      Status::Stopped, false),
        (e(143, None, Some("cli"), None),                 "stopped", Some("by doze containers"),                                            Status::Stopped, false),
        (e(0, None, Some("app"), None),                   "stopped", Some("by the app"),                                        Status::Stopped, false),
        (e(137, None, Some("cli"), Some(10)),             "stopped", Some("ended after 10 s"), Status::Stopped, false),
        (e(137, None, Some("app"), Some(3)),              "stopped", Some("ended after 3 s"), Status::Stopped, false),
        (e(137, None, Some("docker stop"), Some(0)),      "stopped", Some("ended at once"), Status::Stopped, false),
        (e(137, None, None, None),                        "killed",  Some("exit code 137"),                                     Status::Failed,  true),
        (e(137, None, Some("docker kill"), None),         "killed",  Some("by docker kill"),                                    Status::Failed,  true),
        (e(137, Some(true), Some("cli"), Some(10)),       "out of memory", Some("by doze containers"),                                      Status::Failed,  true),
        (e(137, Some(true), None, None),                  "out of memory", Some("exit code 137"),                               Status::Failed,  true),
        (e(139, None, None, None),                        "crashed", Some("exit code 139"),                                     Status::Failed,  true),
        (e(139, None, Some("cli"), Some(10)),             "crashed", Some("by doze containers"),                                            Status::Failed,  true),
        (e(1, None, None, None),                          "exited",  Some("exit code 1"),                                       Status::Failed,  true),
    ];
    for (how, word, why, status, cross) in &table {
        let c = ended(how);
        let at = (how.code, how.oom, how.by, how.forced);
        assert_eq!(crate::ending::word(&c), *word, "{at:?}");
        assert_eq!(reason(&c, None, NOW).as_deref(), *why, "{at:?}");
        assert_eq!(Status::of(&c), *status, "{at:?}");
        assert_eq!(
            crate::container::mark(&c) == crate::text::Mark::CROSS,
            *cross,
            "{at:?}"
        );
    }
    let cron = ended(&e(137, None, Some("cli"), Some(10)));
    assert_eq!(crate::ending::state(&cron), "stopped (137)");
    assert_eq!(
        crate::ending::sentence(&cron, &Invocation::DZC).as_deref(),
        Some("It was stopped by dzc: it didn't exit on its own, so it was ended after 10 s (137)")
    );
    assert!(!crate::why::failed(&cron, &[]), "nothing to explain");
    let items: Vec<Container> = table.iter().map(|(how, ..)| ended(how)).collect();
    assert_eq!(counts(&items), ["0 awake", "6 stopped", "7 failed"]);
}
