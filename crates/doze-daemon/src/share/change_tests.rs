//! What a change of a shared container costs those who use it, with the containers engine a scripted one: the image is
//! there before anything is stopped, and nobody loses sight of data they were not told of.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::fake::{Seen, Shared, daemon, daemon_of, folder, settings};
use crate::container::reset_tests::{
    HELLO, HERE, OURS, always, asked, done, fault, on, volume, volumes,
};
use crate::share::Limits;
use doze_bind::Addressing;
use doze_containers_client::fake::FakeEngine;
use doze_control::{Op, Response, ShareAsk, fault as code};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

const DATA: &str = "shared.db.data";

/// An engine with db's container, made from the first settings on its volume; it has the image `echo:1` alone, and
/// `pull` is what it answers to a pull.
fn lines(pull: &str) -> Vec<String> {
    let labels = json!({"dev.doze.stack": "shared", "dev.doze.block": "db"});
    let mount =
        json!({"Volume": {"name": DATA, "target": "/data", "read_only": false, "nocopy": false}});
    let made = json!({"ok": {"container": {"id": OURS, "name": "shared.db", "image": "echo:1", "image_digest":
        format!("sha256:{}", "b".repeat(64)), "phase": "running", "created_ms": 1, "started_ms": 2,
        "request": {"labels": labels, "mounts": [mount]}, "sleep": {"rule": "never"}}}});
    let image = json!({"ok": {"images": [{"digest": format!("sha256:{}", "b".repeat(64)),
        "references": ["docker.io/library/echo:1"], "platform": {"os": "linux", "architecture": HERE},
        "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}]}});
    vec![
        HELLO.to_owned(),
        always("container.inspect", &made),
        always("image.list", &image),
        pull.to_owned(),
        always("volume.list", &volumes(&[volume(DATA, labels, &[OURS])])),
        always("container.stop", &done()),
        always("container.remove", &done()),
        always("volume.create", &done()),
        always("container.create", &made),
    ]
}

/// db, used by shop and blog, with a client connected, and the engine it is in.
async fn used(tag: &str, pull: &str) -> (Shared, FakeEngine, TcpStream) {
    let (s, fake) = in_engine(&folder(tag), &lines(pull).join("\n")).await;
    let at = s.told(Op::ShareReady, "db", "shop").await.address;
    s.told(Op::ShareReady, "db", "blog").await;
    let client = TcpStream::connect(at).await.unwrap();
    (s, fake, client)
}

/// The daemon in `dir`, with the engine that answers with `lines`.
async fn in_engine(dir: &std::path::Path, lines: &str) -> (Shared, FakeEngine) {
    let seen = Arc::<Seen>::default();
    seen.contained.store(true, Ordering::SeqCst);
    let limits = Limits {
        answer: Duration::from_secs(5),
        start: Duration::ZERO,
        again: Duration::from_millis(20),
        ..Limits::default()
    };
    let at = crate::container::engine_socket(&dir.join("home"));
    let fake = FakeEngine::start(at.parent().unwrap(), lines).unwrap();
    (daemon_of(dir, Addressing::Off, limits, seen).await, fake)
}

async fn served(client: &mut TcpStream) -> bool {
    let mut back = [0u8; 2];
    client.write_all(b"hi").await.is_ok() && client.read_exact(&mut back).await.is_ok()
}

fn wants(s: &Shared, image: &str) -> ShareAsk {
    ShareAsk {
        settings: settings(image, s.port),
        change: true,
        ..s.ask("db", "blog")
    }
}

/// How far its first start came on its volume, as doze has it written down.
fn notes(s: &Shared, volume: &serde_json::Value) {
    let state = super::fake::host(&s.dir.join("home")).cluster_dir("db");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        std::path::Path::new(&state).join("first-start.json"),
        json!({DATA: volume}).to_string(),
    )
    .unwrap();
}

/// The same image with other settings.
fn another_password(s: &Shared) -> ShareAsk {
    ShareAsk {
        settings: json!({"port": s.port, "container": {"image": "echo:1", "port": s.port, "env": {"PASSWORD": "another"},
            "volumes": [{"name": "data", "path": "/data", "read_only": false}]}}),
        ..wants(s, "echo:1")
    }
}

async fn change(s: &Shared, ask: &ShareAsk) -> Response {
    s.call(Op::ShareJoin, ask.clone()).await
}

/// The image is a typing mistake: who asked is told, and nobody else notices.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_that_cannot_be_had_changes_nothing_for_anybody() {
    let no = fault("not-found", "no image echo:2 there");
    let (s, fake, mut client) = used("typo", &on("image.pull", &no)).await;
    let (record, stops) = (s.record(), asked(&fake, "container.stop").len());
    let r = change(&s, &wants(&s, "echo:2")).await;
    assert!(!r.ok);
    for said in ["no image echo:2 there", "is not changed"] {
        assert!(r.error.contains(said), "{said:?} in {}", r.error);
    }
    assert_eq!(s.record(), record);
    assert!(served(&mut client).await, "nobody is cut off");
    assert_eq!(asked(&fake, "container.stop").len(), stops);
    // The other project's next start is not refused.
    assert!(s.call(Op::ShareJoin, s.ask("db", "shop")).await.ok);
    assert_eq!(asked(&fake, "image.pull").len(), 1);
    s.end().await;
}

/// Every project that uses it is told, so that what needs it is not started on a part of a database.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_uses_one_at_work_on_its_first_start_is_told() {
    let (s, fake, _client) = used("told", "").await;
    let mut ask = another_password(&s);
    ask.settings["container"]["ready"] = json!({"kind": "exec", "arg": "pg_isready"});
    let r = change(&s, &ask).await;
    assert!(r.ok, "{}", r.error);
    let ready = async || {
        let as_it_is = ShareAsk {
            settings: serde_json::Value::Null,
            ..s.ask("db", "shop")
        };
        let r = s.call(Op::ShareReady, as_it_is).await;
        r.share.unwrap_or_else(|| panic!("{}", r.error)).at_work
    };
    assert_eq!(ready().await, "");
    let db = s.d.container("db").unwrap();
    assert_eq!(asked(&fake, "container.exec").len(), 0);
    db.is_shut_on_its_first_start();
    let port = s.port;
    assert_eq!(
        ready().await,
        format!("nothing listens on its port {port} yet")
    );
    let looks = asked(&fake, "container.exec").len();
    assert_eq!(looks, 1, "it is looked at for who waits");
    s.end().await;
}

/// A `doze up` that would cut it asks for its data until that is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_at_work_is_looked_at_for_an_up_that_waits() {
    let (s, fake, _client) = used("data", "").await;
    let mut ask = another_password(&s);
    ask.settings["container"]["ready"] = json!({"kind": "exec", "arg": "pg_isready"});
    assert!(change(&s, &ask).await.ok);
    for looks in [0, 1] {
        let data = crate::data::answer(&s.d, &["db".to_owned()]).await;
        assert!(data.ok, "{}", data.error);
        assert_eq!(asked(&fake, "container.exec").len(), looks);
        s.d.container("db").unwrap().is_shut_on_its_first_start();
    }
    s.end().await;
}

/// It is made again for other settings, which would cut that: nobody who asks for them asked for a half made database.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_at_work_on_its_first_start_is_not_changed() {
    let (s, fake, mut client) = used("first", "").await;
    notes(
        &s,
        &json!({"id": DATA, "settled": false, "first": "begun", "keeps": "sets-up", "run": format!("{OURS}/2")}),
    );
    let (record, stops) = (s.record(), asked(&fake, "container.stop").len());
    let r = tokio::time::timeout(Duration::from_secs(10), change(&s, &another_password(&s)))
        .await
        .expect("it is refused at once");
    assert!(!r.ok);
    for said in ["runs on as it was", "it has not finished its first start"] {
        assert!(r.error.contains(said), "{said:?} in {}", r.error);
    }
    assert_eq!(s.record(), record);
    assert!(served(&mut client).await, "nobody is cut off");
    assert_eq!(asked(&fake, "container.stop").len(), stops);
    s.end().await;
}

/// What its first start left is in question: each start is told that and the ways out, not when the next try is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_was_cut_off_says_so_each_time_it_is_asked_for() {
    let lines = lines("").join("\n").replace("\"running\"", "\"asleep\"");
    let dir = folder("half");
    let (s, _fake) = in_engine(&dir, &lines).await;
    s.told(Op::ShareJoin, "db", "shop").await;
    let cut = json!({"half": {"how": "it was stopped before it was ready"}});
    notes(
        &s,
        &json!({"id": DATA, "settled": false, "first": cut, "keeps": "sets-up"}),
    );
    for asked in 0..3 {
        let r = s.call(Op::ShareReady, s.ask("db", "shop")).await;
        assert!(
            !r.ok && !r.error.contains("the next try"),
            "{asked}: {}",
            r.error
        );
        for said in [
            "was not finished",
            "doze up --as-is",
            "doze containers reset db",
        ] {
            assert!(r.error.contains(said), "{asked}: {said:?} in {}", r.error);
        }
    }
    s.end().await;
}

/// A newer doze would take this daemon's place, whose stop puts the container to sleep: nobody is connected, and its first
/// start goes on all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_doze_does_not_take_over_in_a_first_start() {
    let (s, _fake, client) = used("newer", "").await;
    drop(client);
    for _ in 0..200 {
        if s.d.engine().get("db").unwrap().conns == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let begun = |settled: bool| json!({"id": DATA, "settled": settled, "first": "begun", "keeps": "sets-up", "run": format!("{OURS}/2")});
    notes(&s, &begun(false));
    s.d.container("db").unwrap().is_shut_on_its_first_start();
    let build = doze_control::Build {
        version: "v9.0.0".into(),
        protocol: 2,
        ..Default::default()
    };
    let ask = doze_control::Request::share_stop(&build);
    let r = crate::unary::answer(&s.d, &ask).await;
    assert_eq!(r.code, code::IN_USE, "{}", r.error);
    assert!(
        r.error.contains("db has not finished its first start"),
        "{}",
        r.error
    );
    notes(&s, &begun(true));
    let r = crate::unary::answer(&s.d, &ask).await;
    assert!(r.ok, "{}", r.error);
    s.end().await;
}

/// It can take minutes, and the others go on meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_image_holds_nobody_up() {
    let open = json!({"on": "image.pull", "frames": [{"ok": {"done": {}}}]}).to_string();
    let (s, fake, mut client) = used("slow", &open).await;
    let slow = wants(&s, "echo:2");
    let pulls = {
        let d = s.d.clone();
        let ask = doze_control::Request::share(Op::ShareJoin, slow);
        tokio::spawn(async move { crate::unary::answer(&d, &ask).await })
    };
    while asked(&fake, "image.pull").is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let others = async {
        s.told(Op::ShareReady, "db", "shop").await;
        s.told(Op::ShareReady, "db", "wiki").await;
    };
    tokio::time::timeout(Duration::from_secs(3), others)
        .await
        .expect("they do not wait for the pull");
    assert!(served(&mut client).await);
    // Whoever looks at the one that runs sees what is on its way for it.
    let coming = s.view("db").await.pulling.expect("nothing says so");
    assert!(coming.said.contains("echo:2"), "{}", coming.said);
    let end = fault("internal", "the network went away");
    // It is seen a moment before it is open.
    while fake.push("image.pull", &end) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let r = pulls.await.unwrap();
    assert!(
        !r.ok && r.error.contains("the network went away"),
        "{}",
        r.error
    );
    assert_ne!(r.code, code::DIFFERS);
    assert!(served(&mut client).await);
    assert!(s.view("db").await.pulling.is_none());
    s.end().await;
}

/// It is out of the run while it is made again, and nobody turned it off: whoever looks meanwhile is not told that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_that_is_made_again_is_not_said_to_be_off() {
    let s = daemon(&folder("said")).await;
    s.told(Op::ShareReady, "db", "blog").await;
    let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watch = {
        let (d, over) = (s.d.clone(), over.clone());
        std::thread::spawn(move || {
            let (mut kept, mut said) = (0, 0);
            while !over.load(Ordering::SeqCst) {
                let around = d.around();
                let seen = d.engine().get("db").filter(|i| i.off);
                if let Some(i) = seen {
                    kept += 1;
                    said += usize::from(crate::view::view(d.engine(), &i, None, &around).disabled);
                }
                // A lock taken again at once is never let go for another.
                std::thread::sleep(Duration::from_micros(50));
            }
            (kept, said)
        })
    };
    let r = change(&s, &wants(&s, "echo:2")).await;
    over.store(true, Ordering::SeqCst);
    let (kept, said) = watch.join().unwrap();
    assert!(r.ok, "{}", r.error);
    assert!(kept > 0, "it was not seen while it was out of the run");
    assert_eq!(said, 0, "of {kept} looks");
    // Turned off by a person, it is said to be.
    s.d.engine().set_off("db", true).await.unwrap();
    let i = s.d.engine().get("db").unwrap();
    assert!(crate::view::view(s.d.engine(), &i, None, &s.d.around()).disabled);
    s.end().await;
}

/// The daemon may still be stopping the container as it was when it is to run with other settings: the one that starts then
/// has the same name in the engine, so it waits until that stop is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_of_the_container_as_it_was_is_over_before_the_next_runs() {
    let (s, fake, _client) = used("stopping", "").await;
    let before = s.d.inner.containers.of_block("db").unwrap();
    // That of its first start.
    while asked(&fake, "container.create").is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let had = asked(&fake, "container.stop").len();
    fake.hold("container.stop");
    let stops = tokio::spawn(async move {
        crate::container::stop_all_left(&[before], &Default::default()).await
    });
    while asked(&fake, "container.stop").len() == had {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let ask = another_password(&s);
    let changes = {
        let (d, ask) = (
            s.d.clone(),
            doze_control::Request::share(Op::ShareJoin, ask),
        );
        tokio::spawn(async move { crate::unary::answer(&d, &ask).await })
    };
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        !changes.is_finished(),
        "it may start while it is being stopped"
    );
    fake.let_go("container.stop");
    stops.await.unwrap();
    let r = changes.await.unwrap();
    assert!(r.ok, "{}", r.error);
    s.end().await;
}

/// The platform is a setting like the image: the image that is there is for another one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_platform_is_fetched_before_anything_is_stopped() {
    let (own, other) = match std::env::consts::ARCH {
        "x86_64" => ("amd64", "arm64"),
        _ => ("arm64", "amd64"),
    };
    let no = format!("no image for linux/{other}; there are images for linux/{own}");
    let no = fault("registry", &no);
    let (s, fake, mut client) = used("platform", &on("image.pull", &no)).await;
    let stops = asked(&fake, "container.stop").len();
    let mut ask = wants(&s, "echo:1");
    ask.settings["container"]["platform"] = format!("linux/{other}").into();
    let r = change(&s, &ask).await;
    assert!(
        r.error.contains(&format!("platform = \"linux/{own}\"")),
        "{}",
        r.error
    );
    let pulls = asked(&fake, "image.pull");
    assert_eq!(pulls[0]["platform"]["architecture"], other);
    assert!(served(&mut client).await, "nobody is cut off");
    assert_eq!(asked(&fake, "container.stop").len(), stops);
    s.end().await;
}
