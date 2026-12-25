//! What a change of a shared container costs those who use it, with the containers engine a scripted one: the image is
//! there before anything is stopped, and nobody loses sight of data they were not told of.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::fake::{Seen, Shared, daemon, daemon_of, folder, settings};
use crate::container::reset_tests::{HELLO, OURS, always, asked, done, fault, on, volume, volumes};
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
        "references": ["docker.io/library/echo:1"], "platform": {"os": "linux", "architecture": "arm64"},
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
    let seen = Arc::<Seen>::default();
    seen.contained.store(true, Ordering::SeqCst);
    let limits = Limits {
        answer: Duration::from_secs(5),
        start: Duration::ZERO,
        again: Duration::from_millis(20),
        ..Limits::default()
    };
    let dir = folder(tag);
    let at = crate::container::engine_socket(&dir.join("home"));
    let fake = FakeEngine::start(at.parent().unwrap(), &lines(pull).join("\n")).unwrap();
    let s = daemon_of(&dir, Addressing::Off, limits, seen).await;
    let at = s.told(Op::ShareReady, "db", "shop").await.address;
    s.told(Op::ShareReady, "db", "blog").await;
    let client = TcpStream::connect(at).await.unwrap();
    (s, fake, client)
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
