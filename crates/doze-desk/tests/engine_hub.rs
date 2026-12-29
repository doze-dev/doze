//! The engine hub against an engine on a real socket (the scripted one every client is tested against): what it
//! reads when it connects, that looking wakes nothing, the one hint, an event folded as it arrives, and an engine
//! that goes.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use doze_containers_client::control::VmPhase;
use doze_containers_client::fake::FakeEngine;
use doze_desk::containers::fixtures::{NOW, day, evening};
use doze_desk::containers::{EngineState, Reach};
use doze_desk::{EngineSource, Hub, Options};
use serde_json::{Value, json};

fn run_dir(name: &str) -> PathBuf {
    // Short: a Unix socket's path has little room.
    let dir = std::env::temp_dir().join(format!("dzh-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn line(on: &str, frames: Value) -> String {
    json!({"on": on, "frames": frames, "repeat": true}).to_string()
}

/// A script that answers everything the hub reads with what `state` holds, and leaves its streams open.
fn script(state: &EngineState) -> String {
    let done = json!([{"ok": {"done": {}}}]);
    let containers: Vec<_> = state.containers.iter().map(|c| &c.view).collect();
    [
        json!({"hello": {"proto": 1, "version": "0.1.2"}}).to_string(),
        line("engine.status", json!([{"ok": {"engine": state.engine}}])),
        line(
            "container.list",
            json!([{"ok": {"containers": containers}}]),
        ),
        line("image.list", json!([{"ok": {"images": state.images}}])),
        line("volume.list", json!([{"ok": {"volumes": state.volumes}}])),
        line(
            "disk.usage",
            json!([{"ok": {"disk": {"images_bytes": 1, "containers_bytes": 2, "volumes_bytes": 3,
                "build_cache_bytes": 0, "logs_bytes": 4, "reclaimable_bytes": 0}}}]),
        ),
        line(
            "disk.reclaim",
            json!([{"ok": {"reclaimed": {"dry_run": true, "images": [], "bytes": 0}}}]),
        ),
        line("events", done.clone()),
        line("stats", done),
        line("engine.wake", json!([{"ok": {"engine": day().engine}}])),
    ]
    .join("\n")
}

fn hub(engine: &FakeEngine, run: &std::path::Path) -> Hub {
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(engine.socket().to_owned());
    Hub::start(o)
}

/// An engine that hangs keeps the connection it has open and greets nobody: it is said to not answer, since its last word,
/// until it answers again. One that is well and silent is asked once.
#[test]
fn an_engine_that_hangs_is_said_to_and_a_quiet_one_is_asked_once() {
    let run = run_dir("hang");
    let engine = FakeEngine::start(&run, &script(&day())).unwrap();
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(engine.socket().to_owned());
    (o.every, o.ask_after) = (Duration::from_millis(20), Duration::from_millis(300));
    let hub = Hub::start(o);
    until("connected", || hub.engine().reach == Reach::Connected);
    let asked = || {
        engine
            .ops()
            .iter()
            .filter(|o| *o == "engine.status")
            .count()
    };
    until("asked", || asked() == 2);
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!((asked(), hub.engine().reach), (2, Reach::Connected));

    engine.hold("hello");
    hub.set_visible(false);
    hub.set_visible(true);
    until("not answering", || hub.engine().hangs_since.is_some());
    let e = hub.engine();
    assert_eq!((e.reach, e.hangs_since), (Reach::Lost, Some(e.heard_ms)));
    engine.let_go("hello");
    hub.set_visible(false);
    hub.set_visible(true);
    until("back", || {
        let e = hub.engine();
        e.reach == Reach::Connected && e.hangs_since.is_none()
    });
}

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_hub_reads_what_the_engine_keeps_and_looking_wakes_nothing() {
    let run = run_dir("reads");
    let engine = FakeEngine::start(&run, &script(&evening())).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    let seen = h.engine();
    assert_eq!(seen.engine.as_ref().unwrap().vm, VmPhase::Asleep);
    assert_eq!(seen.containers, evening().containers);
    assert!(seen.disk.is_some() && seen.reclaimable.is_some());
    until("the events stream", || engine.open("events") == 1);
    // A window that shows samples the meters; neither that nor anything read wakes the engine.
    h.set_visible(true);
    until("the meters", || engine.open("stats") == 1);
    std::thread::sleep(Duration::from_millis(200));
    let ops = engine.ops();
    for never in [
        "engine.wake",
        "container.start",
        "container.exec",
        "engine.stop",
    ] {
        assert!(!ops.iter().any(|o| o == never), "{never} was sent: {ops:?}");
    }
    assert!(
        ops.iter().all(|o| [
            "engine.status",
            "container.list",
            "image.list",
            "volume.list",
            "disk.usage",
            "disk.reclaim",
            "events",
            "stats"
        ]
        .contains(&o.as_str())),
        "{ops:?}"
    );
    // The dry clean-up asks for nothing to be removed.
    assert!(
        engine
            .seen()
            .iter()
            .filter(|l| l.contains("disk.reclaim"))
            .all(|l| l.contains(r#""dry_run":true"#))
    );
    drop(h);
    drop(engine);
    let _ = std::fs::remove_dir_all(&run);
}

#[test]
fn an_engine_that_goes_is_not_started_again() {
    let run = run_dir("gone");
    let empty = EngineState {
        known: doze_containers_view::fold::EngineModel {
            engine: evening().known.engine,
            ..Default::default()
        },
        ..EngineState::default()
    };
    let engine = FakeEngine::start(&run, &script(&empty)).unwrap();
    let socket = engine.socket().to_owned();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    drop(engine);
    until("lost", || h.engine().reach != Reach::Connected);
    // Something else now listens where the engine did (as launchd does, to start it on a connection) and no
    // daemon holds the lock: the hub's redial does not connect.
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        listener.accept().is_err(),
        "the hub connected to a socket no daemon serves"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&run);
}

/// What happens to the front door, and when the engine connects.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// A doze program takes the front door (the registry names a live holder).
    Held,
    /// It lets it go (its entry is gone).
    Gone,
    /// The engine comes up and the hub connects to it.
    Connect,
}

/// The front door as the registry under `home` says, and the hub's look at it (its refresh, as its interval does).
fn front_door(h: &Hub, home: &std::path::Path, held: bool) {
    std::fs::create_dir_all(home).unwrap();
    let names = if held {
        json!({"_ingress": {"pid": std::process::id(), "owner": "doze-app", "target": "0.0.0.0:80"}})
    } else {
        json!({})
    };
    std::fs::write(home.join("names.json"), names.to_string()).unwrap();
    h.refresh();
}

/// happy_kare's address as its list row shows it (less its "+n" of other addresses) and as its page does.
fn addresses(h: &Hub) -> (String, String) {
    use doze_desk::containers::{container_page, containers};
    let e = h.engine();
    let list = containers(&e, true, NOW)
        .groups
        .iter()
        .flat_map(|g| g.rows.clone())
        .find(|r| r.name == "happy_kare")
        .map(|r| r.address.split(" +").next().unwrap_or_default().to_owned())
        .unwrap_or_default();
    let page = container_page(&e, "happy_kare", NOW)
        .and_then(|p| p.page.reach.first().map(|f| f.v.clone()))
        .unwrap_or_default();
    (list, page)
}

/// One row: the steps in order. After each, what the hub holds says the front door as the registry does, connected or
/// not; once connected, happy_kare's list row and page show the one address it says.
fn one_row(n: usize, steps: &[Step]) {
    let run = run_dir(&format!("fd{n}"));
    let home = run.join("home");
    let mut o = Options::new(home.clone());
    o.engine = EngineSource::Socket(run.join("engine.sock"));
    // Names work here, with the front door as this home's registry says it; no test's home is served for real.
    o.names_here =
        |home| doze_names::Here::of(true, doze_names::peek(home).front_door_port().is_some());
    let h = Hub::start(o);
    let (mut engine, mut held) = (None, false);
    for (i, step) in steps.iter().enumerate() {
        match step {
            Step::Held | Step::Gone => {
                held = matches!(step, Step::Held);
                front_door(&h, &home, held);
            }
            Step::Connect => {
                engine = Some(FakeEngine::start(&run, &script(&day())).unwrap());
                until("connected", || h.engine().reach == Reach::Connected);
            }
        }
        let at = format!("row {n} {steps:?}, after step {i}");
        assert_eq!(h.engine().here, doze_names::Here::of(true, held), "{at}");
        if engine.is_some() {
            let (list, page) = addresses(&h);
            let want = if held {
                "happy-kare.containers.doze"
            } else {
                "happy-kare.containers.doze:8080"
            };
            assert_eq!((list.as_str(), page.as_str()), (want, want), "{at}");
        }
    }
    drop(h);
    drop(engine);
    let _ = std::fs::remove_dir_all(&run);
}

/// The front door coming and going, before and after the engine connects: the list and a container's page read the
/// one answer the hub keeps, so they agree in every row (they once did not: the list's was read only on connecting).
#[test]
fn the_list_and_a_page_agree_on_the_front_door_whenever_it_moves() {
    use Step::{Connect, Gone, Held};
    let table: [&[Step]; 7] = [
        &[Connect],
        &[Held, Connect],
        &[Connect, Held],
        &[Held, Connect, Gone],
        &[Held, Gone, Connect],
        &[Connect, Held, Gone, Held],
        &[Held, Gone, Held, Connect, Gone],
    ];
    std::thread::scope(|s| {
        for (n, steps) in table.iter().enumerate() {
            s.spawn(move || one_row(n, steps));
        }
    });
}

/// A sample of the meters is said as the meters moving, never as a change of the engine's state: a window glanced at
/// takes a change of state in at once and the meters on its grid, and an awake VM samples every two seconds.
#[test]
fn a_sample_is_told_as_meters_not_as_a_change_of_state() {
    use doze_desk::Parts;
    let run = run_dir("meters");
    let engine = FakeEngine::start(&run, &script(&day())).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    h.set_visible(true);
    until("the meters", || engine.open("stats") == 1);
    // What was said while connecting is not the sample's. A batch the reader was too slow for is kept and sent with
    // the next, so read until nothing more comes.
    let mut quiet = 0;
    while quiet < 5 {
        std::thread::sleep(Duration::from_millis(100));
        quiet = if h.updates().try_recv().is_ok() {
            0
        } else {
            quiet + 1
        };
    }
    let id = day().containers[0].id.clone();
    let mut said = Parts::NONE;
    for n in 1..=5u64 {
        let sample = json!({"event": {"event": "stats", "seq": n, "at_ms": NOW + n * 2_000, "containers": [
            {"id": id, "memory_bytes": (60 + n) << 20, "cpu_usec": n * 1_000, "pids": 3}]}});
        assert_eq!(engine.push("stats", &sample), 1);
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) && !said.contains(Parts::ENGINE_METERS) {
        if let Ok(b) = h.updates().try_recv() {
            said |= b.hub;
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert!(
        said.contains(Parts::ENGINE_METERS),
        "the samples were not told: {said:?}"
    );
    assert!(
        !said.contains(Parts::ENGINE),
        "five samples were told as a change of state: {said:?}"
    );
    assert!(!h.engine().meters.is_empty(), "the samples were folded");
    drop(h);
    drop(engine);
    let _ = std::fs::remove_dir_all(&run);
}
