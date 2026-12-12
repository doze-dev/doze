//! One stock, every surface: after each writer of what the engine keeps (a build, an rmi, a volume removed, `dzc
//! clean`, a pull, the app's clean-up, a Compose project brought up, a stack making its volume), the app's hub, the
//! terminal UI and `doze containers` say the same images, the same users of each, the same owner of each container
//! and the same clean-up. The engine is the scripted one; what it tells after each writer is the difference it
//! keeps (`Image`, `ImageRemoved`, `Volume`, `VolumeRemoved`, `Disk`, `Container`), as the engine's `retell` does.
//! The hub and the terminal UI fold those (one fold, doze-containers-view's) and read nothing again; the CLI reads.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/stock_world.rs"]
mod stock_world;

use doze_cli::Terminals;
use doze_containers_client::control::Event;
use doze_containers_client::fake::FakeEngine;
use doze_containers_view::container::GroupKind;
use doze_containers_view::fold::images_only;
use doze_containers_view::shelf;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

use stock_world::*;
fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Who asks the engine for a writer's change: someone outside every surface (Docker's CLI, Compose, a stack), or
/// one of the surfaces under test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Outside,
    Cli,
    App,
}

/// A writer: its name, and what it does to what the engine keeps.
type Writer = (&'static str, fn(&mut World));

/// The writers, each as what it does to what the engine keeps.
fn writers() -> Vec<Writer> {
    vec![
        ("docker build", |w| w.images.push(image(5, "blog-api:dev"))),
        ("docker rmi", |w| {
            w.images.retain(|i| i.references[0] != "old/billing:4")
        }),
        ("docker volume rm", |w| {
            w.volumes.retain(|v| v.name != "scratch")
        }),
        ("dzc clean", |w| {
            w.images
                .retain(|i| i.used_by.as_ref().is_none_or(|u| !u.is_empty()))
        }),
        ("docker pull", |w| w.images.push(image(6, "redis:8"))),
        ("the app's clean-up", |w| {
            w.images
                .retain(|i| i.used_by.as_ref().is_none_or(|u| !u.is_empty()))
        }),
        ("compose up", |w| {
            let web = container(
                "blog-web-1",
                7,
                json!({"com.docker.compose.project": "blog", "com.docker.compose.service": "web"}),
            );
            w.images.push(image(7, "blog-web"));
            w.volumes.push(volume(
                "blog_data",
                &[&web],
                json!({"com.docker.compose.project": "blog"}),
            ));
            w.containers.push(web);
        }),
        ("doze up makes a volume", |w| {
            w.volumes
                .push(volume("shop_cache", &[], json!({"dev.doze.stack": "shop"})))
        }),
    ]
}

fn start() -> World {
    let own = container("happy_kare", 1, json!({}));
    let db = container(
        "shop-db",
        2,
        json!({"dev.doze.stack": "shop", "dev.doze.block": "db"}),
    );
    let mut w = World {
        images: vec![
            image(1, "nginx"),
            image(2, "postgres:17"),
            image(3, "old/billing:4"),
            image(4, "postgres:16"),
        ],
        volumes: vec![
            volume("shop_pgdata", &[&db], json!({"dev.doze.stack": "shop"})),
            volume("scratch", &[], json!({})),
        ],
        containers: vec![own, db],
    };
    w.settle();
    w
}

/// The CLI's word on the stock: each image's users by id, each container's owner, and the clean-up (images only).
fn cli(sb: &fixture::Sandbox, host: &fixture::FakeHost, w: &World, step: &str) {
    let json = |line: &str| -> Value {
        let args: Vec<&str> = line.split(' ').collect();
        let ran = fixture::run(sb, host, Terminals::default(), false, &args);
        assert_eq!(ran.code, 0, "{step}: doze {line}: {}", ran.stderr);
        serde_json::from_str(&ran.stdout).unwrap()
    };
    let images = json("containers images -o json");
    let mut said: Vec<(String, Value)> = images["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["digest"].as_str().unwrap().to_owned(),
                i["usedBy"].clone(),
            )
        })
        .collect();
    let mut want: Vec<(String, Value)> = w
        .images
        .iter()
        .map(|i| {
            (
                i.digest.to_string(),
                json!(i.used_by.clone().unwrap_or_default()),
            )
        })
        .collect();
    // An empty list is left out of a document.
    for (_, u) in &mut said {
        if u.is_null() {
            *u = json!([]);
        }
    }
    said.sort_by(|a, b| a.0.cmp(&b.0));
    want.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(said, want, "{step}: doze containers images");
    let listed = json("containers -a -o json");
    let mut owners: Vec<(String, Value)> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap().to_owned(), c["partOf"].clone()))
        .collect();
    owners.sort_by(|a, b| a.0.cmp(&b.0));
    let mut want: Vec<(String, Value)> = w
        .containers
        .iter()
        .map(|c| {
            let part = match GroupKind::of(c) {
                GroupKind::OnTheirOwn => Value::Null,
                GroupKind::Compose(n) => json!({"kind": "compose", "name": n}),
                GroupKind::Stack(n) => json!({"kind": "stack", "name": n}),
            };
            (c.name.clone(), part)
        })
        .collect();
    want.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(owners, want, "{step}: doze containers -a");
    let dry = json("containers clean --dry-run -o json");
    let clean = images_only(&w.reclaim());
    assert_eq!(
        dry["bytes"].as_u64(),
        Some(clean.bytes),
        "{step}: doze containers clean --dry-run"
    );
    assert_eq!(
        dry["images"].as_array().map(Vec::len),
        Some(clean.images.len()),
        "{step}"
    );
}

#[test]
#[allow(clippy::too_many_lines)] // WHY: one table walked step by step; each step's checks read in the order the surfaces see it
fn every_surface_says_the_same_stock_after_every_writer() {
    let sb = fixture::Sandbox::new("stock");
    let run = sb.root.join("run");
    let mut w = start();
    let mut seq = 7;
    let hello = json!({"hello": {"proto": 1, "version": "0.1.9"}}).to_string();
    let streams = [
        r#"{"on": "events", "frames": [{"ok": {"done": {}}}], "repeat": true}"#,
        r#"{"on": "stats", "frames": [{"ok": {"done": {}}}], "repeat": true}"#,
    ];
    let script = [
        vec![hello],
        w.answers(seq),
        streams.map(str::to_owned).to_vec(),
    ]
    .concat()
    .join("\n");
    let fake = FakeEngine::start(&run, &script).unwrap();
    let mut host = fixture::FakeHost {
        system: Some(sb.root.join("system")),
        now: Some(std::time::UNIX_EPOCH + Duration::from_millis(NOW)),
        ..fixture::FakeHost::default()
    };
    host.env
        .insert("DOZE_CONTAINERS_RUN".into(), run.display().to_string());
    // The hub, following the engine as the app does.
    let mut o = doze_desk::Options::new(sb.home());
    o.engine = doze_desk::EngineSource::Socket(fake.socket().to_owned());
    let hub = doze_desk::Hub::start(o);
    until("the hub connected", || fake.open("events") == 1);
    // It follows from where it read, stock and all (no gap between its lists and its events).
    let asked = fake
        .seen()
        .into_iter()
        .find(|l| l.contains(r#""op":"events""#))
        .unwrap();
    assert!(
        asked.contains(r#""since":7"#) && asked.contains(r#""stock":true"#),
        "{asked}"
    );
    // The terminal UI, from the same lists.
    let mut tui = doze_containers_tui::Model::new(
        doze_containers_view::Invocation::DZC,
        doze_containers_view::Os::Mac,
        "0.1.0",
        false,
        NOW,
    );
    let loaded = [
        doze_containers_tui::Msg::Loaded {
            engine: serde_json::from_value(
                json!({"vm": "awake", "running": 2, "version": "0.1.9"}),
            )
            .unwrap(),
            containers: w.containers.clone(),
            disk: Some(w.disk()),
        },
        doze_containers_tui::Msg::Shelf {
            images: w.images.clone(),
            volumes: w.volumes.clone(),
            disk: Some(w.disk()),
            reclaimable: Some(w.reclaim()),
        },
    ];
    for msg in loaded {
        tui = doze_containers_tui::update(tui, msg, NOW).0;
    }
    let reads = |fake: &FakeEngine| {
        fake.ops()
            .iter()
            .filter(|o| *o == "image.list" || *o == "volume.list")
            .count()
    };
    for (step, write) in writers() {
        let mut next = w.clone();
        write(&mut next);
        next.settle();
        let told = w.told(&next);
        assert!(!told.is_empty(), "{step}: the engine tells nothing");
        for line in next.answers(seq + told.len() as u64).iter().rev() {
            fake.answer(line).unwrap();
        }
        let by = match step {
            "dzc clean" => By::Cli,
            "the app's clean-up" => By::App,
            _ => By::Outside,
        };
        let reclaim =
            |fake: &FakeEngine| fake.ops().iter().filter(|o| *o == "disk.reclaim").count();
        let asked = reclaim(&fake);
        match by {
            By::Cli => {
                let ran = fixture::run(
                    &sb,
                    &host,
                    Terminals::default(),
                    false,
                    &["containers", "clean", "-y", "-o", "json"],
                );
                assert_eq!(ran.code, 0, "{step}: {}", ran.stderr);
            }
            By::App => {
                hub.engine_clean().unwrap();
            }
            By::Outside => {}
        }
        assert_eq!(
            reclaim(&fake) > asked,
            by != By::Outside,
            "{step}: the clean-up was asked of the engine"
        );
        let before = reads(&fake);
        for kind in told {
            seq += 1;
            let event = Event {
                seq,
                at_ms: NOW,
                kind,
            };
            assert_eq!(fake.push("events", &json!({"event": event})), 1, "{step}");
            tui = doze_containers_tui::update(tui, doze_containers_tui::Msg::Event(event), NOW).0;
        }
        w = next;
        let truth = seen(&w.containers, &w.images, &w.volumes, Some(&w.reclaim()));
        assert!(truth.one_fact, "{step}");
        until(step, || {
            let e = hub.engine();
            seen(&e.containers, &e.images, &e.volumes, e.dry_run.as_ref()) == truth
        });
        let m = &tui;
        assert_eq!(
            seen(
                &m.containers,
                &m.shelf.images,
                &m.shelf.volumes,
                m.shelf.reclaimable.as_ref()
            ),
            truth,
            "{step}: the terminal UI"
        );
        assert_eq!(
            hub.engine().clean_up().as_ref().and_then(shelf::clean_up),
            m.would().as_ref().and_then(shelf::clean_up),
            "{step}: the app's card and the terminal UI's disk screen"
        );
        assert_eq!(reads(&fake), before, "{step}: the hub read the lists again");
        cli(&sb, &host, &w, step);
    }
    drop(hub);
}
