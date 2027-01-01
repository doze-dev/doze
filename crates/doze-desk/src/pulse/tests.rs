//! Home's words, state by state: the empty Homes, the head calm and called, the day's wakes and where the kept
//! events stop, what sleep keeps free only when measured, the containers tile per engine state, the bar's dots
//! following Needs you, docker pointing elsewhere, a failure quoting its own line, and the first run's checklist.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::attention::{Attention, Item};
use crate::conn::Conn;
use crate::containers::first_run::{State, Step};
use crate::containers::status::{DockerSaid, Own, StatusLine};
use crate::containers::{EngineState, Reach};
use crate::events::EVENTS_KEPT;
use crate::library::Check;
use doze_control::{Event, InstanceView, StatView, Timestamp};
use doze_display::Tone;
use doze_projects::StackKey;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 2026-11-06 14:00 UTC.
fn t0() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_793_973_600)
}

fn at(mins_before: u64) -> SystemTime {
    t0() - Duration::from_secs(mins_before * 60)
}

fn stack(name: &str, insts: serde_json::Value) -> StackView {
    let mut st = StackView::new(StackKey::new(format!("/h/projects/{name}")));
    (st.name, st.dir, st.running) = (name.into(), format!("/code/{name}"), true);
    st.link.conn = Conn::Live;
    st.instances = Arc::new(serde_json::from_value::<Vec<InstanceView>>(insts).unwrap());
    st
}

fn ev(t: SystemTime, kind: &str, inst: &str, cause: &str, took_ms: i64) -> Event {
    serde_json::from_value(json!({
        "seq": 1, "time": Timestamp::from_system_time(t), "kind": kind, "instance": inst,
        "cause": {"kind": cause}, "took": took_ms * 1_000_000,
    }))
    .unwrap()
}

fn market() -> StackView {
    let mut st = stack(
        "market",
        json!([
            {"name": "catalog", "kind": "app", "state": "active", "ram": 40_000_000, "cpu": 1.5, "conns": 2},
            {"name": "db", "kind": "module", "state": "reaped"},
            {"name": "seed", "kind": "task", "state": "reaped"},
        ]),
    );
    st.events = Arc::new(
        vec![
            ev(at(30), "wake", "db", "connection", 0),
            ev(at(30), "ready", "db", "", 41),
            ev(at(20), "sleep", "db", "idle", 0),
            ev(at(3), "wake", "catalog", "connection", 0),
            ev(at(2), "ready", "catalog", "", 38),
            ev(at(1), "ready", "seed", "", 900),
        ]
        .into(),
    );
    st
}

#[test]
fn which_empty_home() {
    use empty::{Empty, empty};
    let table = [
        ((0, 0, 0), Some(Empty::FirstRun)),
        ((0, 0, 3), Some(Empty::ContainersOnly)),
        ((2, 0, 0), Some(Empty::AllStopped)),
        ((2, 0, 4), Some(Empty::AllStopped)),
        ((2, 1, 0), None),
    ];
    for ((s, u, c), want) in table {
        assert_eq!(empty(s, u, c), want, "{s} stacks, {u} up, {c} containers");
    }
}

#[test]
fn the_calm_head_counts_services_and_says_the_last_wake() {
    let st = market();
    let day = wakes::day(std::slice::from_ref(&st), Vec::new(), t0(), Zone::UTC);
    let h = head::head(
        &Attention::default(),
        (&[st], (0, 0)),
        day.last.as_ref(),
        t0(),
    );
    assert!(!h.needs);
    assert_eq!(h.title, "All quiet. 1 stack up, 1 of 2 services awake.");
    assert_eq!(
        h.line,
        "Nothing needs you. Last wake 2m ago: catalog, in 38 ms, for a connection."
    );
    // One at work on its first start serves nobody yet.
    let mut first = market();
    Arc::make_mut(&mut first.instances)[0].first_start = "at_work".into();
    let h = head::head(&Attention::default(), (&[first], (0, 0)), None, t0());
    assert_eq!(h.title, "All quiet. 1 stack up, 0 of 2 services awake.");
    let mut stopped = market();
    stopped.running = false;
    let h = head::head(&Attention::default(), (&[stopped], (0, 0)), None, t0());
    assert_eq!(
        (h.title.as_str(), h.line.as_str()),
        ("All quiet. 1 stack, none up.", "Nothing needs you.")
    );
}

#[test]
fn the_called_head_counts_open_items_and_names_them() {
    let item = |title: &str, stack: &str, inst: &str, fixed| Item {
        title: title.into(),
        stack: stack.into(),
        instance: inst.into(),
        fixed,
        ..Item::default()
    };
    let a = Attention {
        items: vec![
            item("search keeps crashing", "market", "search", false),
            item("docker points at Colima, not Doze", "", "", false),
            item("api keeps crashing", "shop", "api", true),
        ],
        ..Attention::default()
    };
    let h = head::head(&a, (&[], (0, 0)), None, t0());
    assert!(h.needs);
    assert_eq!(h.title, "2 things need you. The rest is fine.");
    assert_eq!(
        h.line,
        "In market, search keeps crashing. Docker points at Colima, not Doze."
    );
}

#[test]
fn wakes_today_skip_tasks_and_say_since_when_the_kept_events_stop() {
    let st = market();
    let d = wakes::day(std::slice::from_ref(&st), Vec::new(), t0(), Zone::UTC);
    assert_eq!((d.count, d.whole), (2, true), "a task's run is not a wake");
    assert_eq!(d.median, Some(Duration::from_millis(38)));
    assert_eq!(d.bars.len(), 15, "00:00 to the 14:00 hour");
    assert_eq!(d.bars[13], 2);
    let w = tiles::woken(&d, Zone::UTC, true);
    assert_eq!(
        (w.title.as_str(), w.sub.as_str(), w.from.as_str()),
        ("Woken today", "times · median 38 ms", "00:00")
    );
    // A stack holding as many events as it keeps, the oldest after midnight: the count says from when.
    let mut busy = market();
    let mut evs = vec![ev(at(100), "sleep", "db", "idle", 0); EVENTS_KEPT - 2];
    evs.extend([
        ev(at(3), "wake", "catalog", "connection", 0),
        ev(at(2), "ready", "catalog", "", 38),
    ]);
    busy.events = Arc::new(evs.into());
    let d = wakes::day(&[busy], Vec::new(), t0(), Zone::UTC);
    assert!(!d.whole);
    let w = tiles::woken(&d, Zone::UTC, true);
    assert_eq!(w.title, "Woken since 12:20");
    assert_eq!(w.sub, "time · in 38 ms");
    // No stack up: its journal is not read, so "nothing woke" is not said.
    let none = wakes::day(&[], Vec::new(), t0(), Zone::UTC);
    assert_eq!(tiles::woken(&none, Zone::UTC, false).sub, "no stack is up");
    assert_eq!(tiles::woken(&none, Zone::UTC, true).sub, "nothing woke");
}

#[test]
fn recent_says_what_why_and_the_wake_time_newest_first() {
    let r = wakes::recent(&[market()], Vec::new(), (t0(), Zone::UTC), 7);
    let lines: Vec<(&str, &str)> = r
        .iter()
        .map(|r| (r.what.as_str(), r.why.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("seed ran", "market"),
            ("catalog woke", "market · in 38 ms · a connection"),
            ("db slept", "market · idle"),
            ("db woke", "market · in 41 ms · a connection"),
        ]
    );
    assert_eq!(r[1].at, "13:58");
    assert_eq!(r[1].tone, Tone::Bright);
}

#[test]
fn kept_free_memory_is_said_only_when_every_asleep_one_was_measured() {
    let mut st = market();
    let e = EngineState::default();
    let a = tiles::asleep(std::slice::from_ref(&st), &e);
    assert_eq!((a.count.as_str(), a.free.as_deref()), ("1", None));
    let stat = StatView {
        name: "db".into(),
        ram: 120 << 20,
        ..StatView::default()
    };
    Arc::make_mut(&mut st.series)
        .entry("db".into())
        .or_default()
        .push(&stat, Some(at(25)));
    let a = tiles::asleep(std::slice::from_ref(&st), &e);
    assert_eq!(a.free.as_deref(), Some("120 MB"));
    assert_eq!(a.sub, "asleep");
}

#[test]
fn running_now_waits_for_the_meters_and_adds_the_parts() {
    let st = market();
    let own = Own {
        bytes: Some(200 << 20),
        cpu: Some(0.5),
    };
    let r = tiles::running(std::slice::from_ref(&st), own, &EngineState::default());
    assert_eq!(r.cpu, "2.0% CPU");
    assert_eq!(r.parts.len(), 2, "no engine answers: no engine part");
    assert!(!r.total.is_empty());
    // A container's memory is in the engine's part (its VM holds it), its CPU in no other.
    let mut with = market();
    let mut insts = (*with.instances).clone();
    insts.extend(serde_json::from_value::<Vec<InstanceView>>(json!([
        {"name": "search", "kind": "container", "state": "active", "ram": 900_000_000, "cpu": 3.0},
    ])).unwrap());
    with.instances = Arc::new(insts);
    let c = tiles::running(&[with], own, &EngineState::default());
    assert_eq!((c.total, c.cpu.as_str()), (r.total, "5.0% CPU"));
    let mut unmeasured = market();
    let mut insts = (*unmeasured.instances).clone();
    insts[0].ram = 0;
    unmeasured.instances = Arc::new(insts);
    let r = tiles::running(&[unmeasured], own, &EngineState::default());
    assert!(
        r.total.is_empty() && r.cpu.is_empty(),
        "an awake service not measured yet"
    );
}

#[test]
fn the_containers_tile_by_engine_state() {
    for (reach, sub) in [
        (Reach::NoEngine, "the engine is not set up"),
        (Reach::Stopped, "the engine is not running"),
        (Reach::Lost, "the engine does not answer"),
        (Reach::Unknown, "looking for the engine"),
    ] {
        let e = EngineState {
            reach,
            ..EngineState::default()
        };
        assert_eq!(tiles::containers(&e, None, 0).sub, sub, "{reach:?}");
    }
    let mut e = crate::containers::fixtures::day();
    e.reach = Reach::Connected;
    let c = tiles::containers(&e, None, 0);
    assert_eq!(c.count, e.containers.len().to_string());
    assert!(c.sub.contains("engine"), "{}", c.sub);
}

#[test]
fn the_bars_dots_follow_needs_you() {
    let line = StatusLine {
        own: "Doze 140 MB".into(),
        engine: Some(("z", "engine asleep 1h".into())),
        running: "2 asleep".into(),
        docker: Some(DockerSaid {
            calm: false,
            text: "docker points at Colima".into(),
            fix: None,
        }),
    };
    let checks = vec![Check {
        name: "https".into(),
        ok: true,
        section: "names",
        ..Check::default()
    }];
    let calm = bar(
        (&[market()], 0),
        &line,
        (&checks, &[]),
        &Attention::default(),
        at(0),
    );
    let tones: Vec<(&str, Tone)> = calm.segs.iter().map(|s| (s.label, s.tone)).collect();
    assert_eq!(
        tones,
        [
            ("Stacks", Tone::Good),
            ("Containers", Tone::Dim),
            ("Names", Tone::Good),
            ("docker", Tone::Warn)
        ]
    );
    assert_eq!(calm.segs[0].value, "1 up · 1 awake");
    assert_eq!(calm.segs[3].value, "points at Colima");
    let a = Attention {
        items: vec![
            Item {
                red: true,
                key: "/h/projects/market".into(),
                ..Item::default()
            },
            Item {
                key: String::new(),
                ..Item::default()
            },
        ],
        ..Attention::default()
    };
    let called = bar((&[market()], 0), &line, (&checks, &[]), &a, at(0));
    assert_eq!(called.segs[0].tone, Tone::Bad);
    assert_eq!(called.segs[2].tone, Tone::Warn);
}

/// The Names part counts Needs you's own machine fold, by name, less the app's part (doze on PATH).
#[test]
fn the_names_part_names_what_needs_you_counts() {
    use crate::attention::{MachinePart, machine_items};
    let part = |section: &str, name: &str, ok| MachinePart {
        section: section.into(),
        name: name.into(),
        ok,
        ..MachinePart::default()
    };
    let parts = vec![
        part("names", "network", false),
        part("domains", "https", false),
        part("names", "resolver", true),
        part("app", "doze on PATH", false),
    ];
    let items = machine_items(&parts, true, 0, 0);
    assert_eq!(items[0].title, "Doze needs to fix 3 things on this Mac");
    let line = StatusLine::default();
    let names = bar((&[], 0), &line, (&[], &parts), &Attention::default(), at(0));
    assert_eq!(names.segs[2].value, "network and https to fix");
}

#[test]
fn docker_elsewhere_is_an_item_with_the_existing_fix() {
    use doze_containers_view::docker::Holder;
    let mut d = crate::containers::fixtures::docker_facts();
    assert!(
        crate::containers::docker_item(&d).is_none(),
        "pointed nowhere: nothing to do"
    );
    d.default_socket.holder = Holder::Colima;
    let it = crate::containers::docker_item(&d).unwrap();
    assert_eq!(it.title, "docker points at Colima, not Doze");
    assert_eq!(it.fixes[0].label, "Show how");
    assert!(it.fixes[0].primary);
    assert!(it.fixes[1].text.contains("shell-init"));
    d.default_socket.holder = Holder::Doze;
    assert!(crate::containers::docker_item(&d).is_none());
}

#[test]
fn this_macs_checklist_is_only_what_is_real() {
    let step = |title, state| Step {
        title,
        state,
        detail: String::new(),
        offer: None,
    };
    let first = [
        step("Find Doze's command line", State::Done),
        step("Find the containers engine", State::Done),
        step("See where docker points", State::Failed),
    ];
    let checks = vec![Check {
        name: "https".into(),
        ok: true,
        section: "names",
        ..Check::default()
    }];
    let m = empty::mac(&first, &checks);
    let titles: Vec<&str> = m.steps.iter().map(|s| s.title).collect();
    assert_eq!(
        titles,
        [
            "Command line",
            ".doze names and https",
            "Container engine",
            "docker"
        ]
    );
    assert_eq!(m.ready, "3 of 4 done");
}

/// A fresh Mac: facts are notes with no button, names a step ahead with the setup as the one primary button.
#[test]
fn a_fresh_macs_facts_have_no_button() {
    let said = |title, state, detail: &str| Step {
        title,
        state,
        detail: detail.into(),
        offer: None,
    };
    let fresh = [
        said(
            "Find Doze's command line",
            State::Failed,
            "no doze beside the app: Doze.app carries one, this build does not",
        ),
        said(
            "Find the containers engine",
            State::Failed,
            crate::containers::first_run::NO_ENGINE,
        ),
        said(
            "See where docker points",
            State::Working,
            "after the engine answers",
        ),
    ];
    let broken = vec![Check {
        name: "network".into(),
        text: "the doze network daemon is not running".into(),
        section: "names",
        ..Check::default()
    }];
    let m = empty::mac(&fresh, &broken);
    let marks: Vec<(Mark, Vec<MacOffer>)> =
        m.steps.iter().map(|s| (s.mark, s.offers.clone())).collect();
    assert_eq!(
        marks,
        [
            (Mark::Note, vec![]),
            (Mark::Ahead, vec![MacOffer::SetUp, MacOffer::Details]),
            (Mark::Note, vec![MacOffer::ShowHow]),
            (Mark::Working, vec![]),
        ]
    );
    assert_eq!(
        m.steps[1].detail,
        "Names need a one-time setup (admin password)."
    );
    assert_eq!(m.ready, "2 first steps");
}

#[test]
fn a_failed_start_quotes_the_programs_own_last_line() {
    let st = stack(
        "market",
        json!([{"name": "search", "kind": "service", "state": "failed",
            "last_error": "search not ready: exited during startup\nError: listen EADDRINUSE 127.0.0.1:7700\n"}]),
    );
    let it = |instance: &str, detail: &str| Item {
        stack: "market".into(),
        instance: instance.into(),
        detail: detail.into(),
        ..Item::default()
    };
    let stacks = [st];
    assert_eq!(
        quote(
            &it("search", "search not ready: exited during startup"),
            &stacks
        )
        .as_deref(),
        Some("Error: listen EADDRINUSE 127.0.0.1:7700")
    );
    // Said already in the detail, or no instance: nothing quoted twice or made up.
    assert_eq!(
        quote(
            &it("search", "Error: listen EADDRINUSE 127.0.0.1:7700"),
            &stacks
        ),
        None
    );
    assert_eq!(quote(&it("", "x"), &stacks), None);
    // A module's condition on the same instance: its own words, never the old failure's line.
    let health = Item {
        kind: "health",
        ..it("search", "replication is 40 s behind")
    };
    assert_eq!(quote(&health, &stacks), None);
}

/// A module's condition (module health) leads Home as any item does: in the head, by stack and instance.
#[test]
fn a_modules_condition_is_in_the_head() {
    let a = Attention {
        items: vec![Item {
            kind: "health",
            red: true,
            stack: "market".into(),
            instance: "db".into(),
            title: "db: replication is behind".into(),
            ..Item::default()
        }],
        ..Attention::default()
    };
    let h = head::head(&a, (&[], (0, 0)), None, t0());
    assert_eq!(h.title, "1 thing needs you. The rest is fine.");
    assert_eq!(h.line, "In market, db: replication is behind.");
}

/// Idle services are counted among the awake and said as idle, in the amber their cells are drawn in: never "awake"
/// and "dozing" side by side.
#[test]
fn a_cards_idle_services_are_part_of_the_awake() {
    let said = |states: &[&str]| {
        let list: Vec<serde_json::Value> = states
            .iter()
            .enumerate()
            .map(|(i, s)| json!({"name": format!("s{i}"), "kind": "app", "state": s}))
            .collect();
        let bits = cards::state_words(&stack("shop", serde_json::Value::Array(list)));
        let text: String = bits.iter().map(|b| b.text.as_str()).collect();
        let idle_tone = bits
            .iter()
            .find(|b| b.text.contains("idle"))
            .map(|b| b.tone);
        (text, idle_tone)
    };
    assert_eq!(
        said(&["idle", "idle"]),
        ("2 awake, all idle".into(), Some("warn"))
    );
    assert_eq!(
        said(&["active", "idle", "reaped"]),
        ("2 awake, 1 idle · 1 asleep".into(), Some("warn"))
    );
    assert_eq!(said(&["active"]), ("1 awake".into(), None));
}

/// A module's condition raised and cleared are news in Recent, in its level's tone.
#[test]
fn recent_says_a_modules_condition_coming_and_going() {
    let mut st = market();
    let health = |t, detail: &str| -> Event {
        let mut e = ev(t, "health", "db", "", 0);
        e.detail = detail.into();
        e
    };
    st.events = Arc::new(
        vec![
            health(at(5), "bad: replication is behind"),
            health(at(4), "cleared: replication is behind"),
        ]
        .into(),
    );
    let r = wakes::recent(&[st], Vec::new(), (t0(), Zone::UTC), 7);
    let said: Vec<(&str, &str, Tone)> = r
        .iter()
        .map(|r| (r.what.as_str(), r.why.as_str(), r.tone))
        .collect();
    assert_eq!(
        said,
        [
            (
                "db is well again",
                "market · replication is behind",
                Tone::Good
            ),
            ("db reported", "market · replication is behind", Tone::Bad),
        ]
    );
}

/// Saved code restarts its app: it was not put to sleep.
#[test]
fn recent_says_a_stop_for_a_saved_file_is_a_restart() {
    let mut st = market();
    let mut stop = ev(at(5), "sleep", "db", "watch", 0);
    stop.cause.by = "server.ts".into();
    st.events = Arc::new(vec![stop].into());
    let r = wakes::recent(&[st], Vec::new(), (t0(), Zone::UTC), 7);
    assert_eq!(r[0].what, "db restarted");
    assert_eq!(r[0].why, "market · server.ts changed");
}

/// A stack of the shared-containers fixture, its journal too.
fn sharing(script: &str) -> StackView {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../doze-control/testdata/shared/{script}.ndjson"));
    let s = doze_control::fixture::Script::load(&path).unwrap();
    let mut st = stack(&s.status.stack, json!([]));
    st.dir = s.status.dir.clone();
    st.instances = Arc::new(s.status.instances.clone());
    let kept: Vec<Event> = s
        .steps
        .iter()
        .filter_map(|x| match x {
            doze_control::fixture::Step::Frame(f) => f.event.clone(),
            _ => None,
        })
        .collect();
    st.events = Arc::new(kept.into());
    st
}

/// The fixture's moment.
fn fixture_now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_791_727_480)
}

#[test]
fn a_shared_container_counts_once_whoever_uses_it() {
    let owner = sharing("shared");
    let stacks = [sharing("market"), sharing("shop")];
    let once = Once::of(crate::shared::Seen {
        owner: Some(&owner),
        stacks: &stacks,
        engine: &[],
        folder: &crate::shared::tests::folder,
    });
    assert_eq!(once.awake(), (3, 5));

    let e = EngineState::default();
    let mut a = tiles::asleep(&stacks, &e);
    let own: usize = a.count.parse().unwrap_or(0);
    once.count_asleep(&mut a, &stacks);
    assert_eq!(a.count, (own + 2).to_string());
    assert!(a.at.ends_with(" · shared mysql-8 and valkey-9"), "{}", a.at);

    let mut c = tiles::containers(&e, None, 0);
    once.say_containers(&mut c);
    assert_eq!(c.shared, "5 shared by 3 stacks");

    let own = Own {
        bytes: Some(200 << 20),
        cpu: Some(0.5),
    };
    let mut r = tiles::running(&stacks, own, &e);
    once.count_running(&mut r);
    assert_eq!(r.note, "shared containers are counted once");
    let last = r.parts.last().unwrap();
    assert!(last.said.starts_with("shared "), "{}", last.said);
}

#[test]
fn recent_says_a_shared_containers_wakes_and_sleeps() {
    let owner = sharing("shared");
    let stacks = [sharing("market"), sharing("shop")];
    let once = Once::new(Some(&owner), &stacks, &[]);
    let said: Vec<String> = once
        .recent(fixture_now(), Zone::UTC)
        .into_iter()
        .map(|(_, r)| format!("{} | {}", r.what, r.why))
        .collect();
    assert_eq!(
        said,
        [
            "analytics started empty | shared · its data is new",
            "postgres-18 slept | shared · nobody was connected",
            "analytics woke | shared · in 230 ms · for a connection",
            "postgres-18 woke | shared · in 250 ms · for shop",
        ]
    );
}

#[test]
fn a_home_that_shares_nothing_says_nothing_of_it() {
    let st = [market()];
    let once = Once::new(None, &st, &[]);
    let e = EngineState::default();
    let (mut a, mut c) = (tiles::asleep(&st, &e), tiles::containers(&e, None, 0));
    let before = (a.clone(), c.clone());
    once.count_asleep(&mut a, &st);
    once.say_containers(&mut c);
    assert_eq!((a, c), before);
    assert_eq!(once.awake(), (0, 0));
}

/// What a stack that does not answer had is said as what it was, and counted nowhere as what is.
#[test]
fn a_stack_that_does_not_answer_is_in_no_figure() {
    let mut lost = market();
    lost.link.conn = Conn::Down;
    lost.link.down_since = Some(at(1));
    let shown = |stacks: &[StackView]| {
        let engine = EngineState::default();
        let line = StatusLine::default();
        let none = Attention::default();
        let bar = bar((stacks, 0), &line, (&[], &[]), &none, at(0));
        let mut tiles = Tiles {
            running: tiles::running(&[], Own::default(), &engine),
            asleep: tiles::asleep(&[], &engine),
            ..Tiles::default()
        };
        tiles.say_silent(stacks);
        (tiles, bar.segs[0].tone)
    };
    let (tiles, tone) = shown(&[lost]);
    assert_eq!(tiles.running.was, "market had 38 MB");
    assert_eq!(tiles.asleep.count, "None");
    assert_eq!(tiles.asleep.sub, "1 in market was asleep");
    assert_eq!(tone, Tone::Bad, "also when it was put aside");
}

/// Also with what is wrong put aside, Home does not call it quiet.
#[test]
fn a_home_with_a_stack_in_trouble_is_not_quiet() {
    let title =
        |st: StackView| head::head(&Attention::default(), (&[st], (0, 0)), None, at(0)).title;
    assert!(title(market()).starts_with("All quiet."));
    let mut lost = market();
    lost.link.conn = Conn::Down;
    lost.link.down_since = Some(at(1));
    assert_eq!(title(lost), "1 stack up, 1 does not answer.");
    let mut left = market();
    left.running = false;
    left.still_runs = Some(Arc::default());
    assert_eq!(title(left), "market is not all stopped.");
}

#[test]
fn the_bar_has_a_word_beside_its_red_dot() {
    let said = |st: StackView, a: &Attention| {
        let line = StatusLine::default();
        let b = bar((&[st], 0), &line, (&[], &[]), a, at(0));
        (b.segs[0].value.clone(), b.segs[0].tone)
    };
    let a = Attention {
        items: vec![Item {
            red: true,
            key: "/h/projects/market".into(),
            ..Item::default()
        }],
        ..Attention::default()
    };
    let needs = "1 up · 1 awake · 1 needs you".to_owned();
    assert_eq!(said(market(), &a), (needs, Tone::Bad));
    let mut st = market();
    st.running = false;
    st.still_runs = Some(Arc::default());
    let (value, tone) = said(st, &Attention::default());
    assert!(value.ends_with("market not all stopped"), "{value}");
    assert_eq!(tone, Tone::Bad);
}
