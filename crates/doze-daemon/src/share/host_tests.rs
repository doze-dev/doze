//! Shared containers added to a running daemon and taken out of it: by whom, in what order, and what the others' clients
//! notice.
#![allow(clippy::unwrap_used)]

use crate::names::Zone;
use crate::share::fake::{Shared, daemon, daemon_with, echoes, folder};
use crate::share::{Limits, Parts};
use doze_bind::Addressing;
use doze_config::shared_image::SharedImage;
use doze_control::{Op, ShareAsk, fault};
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_is_there_from_the_first_ask_to_the_last_part() {
    let s = daemon(&folder("life")).await;
    assert!(s.names().is_empty(), "it starts with none");
    let shop = s.ready("echo:1", "shop").await;
    assert!(echoes(&shop).await);
    // The same image spelled another way, and another project: the same container.
    let blog = s.ready("docker.io/library/echo:1", "blog").await;
    assert_eq!((blog, s.names()), (shop.clone(), vec!["echo-1".to_owned()]));
    // A second engine that wants the same port, with names off.
    let two = s.ready("echo:2", "shop").await;
    assert_ne!(two, shop);
    assert!(echoes(&two).await);
    assert_eq!(
        s.ran(),
        ["make STACK=shop", "make STACK=blog", "make STACK=shop"]
    );
    // The next daemon has them where they were, before anybody asks.
    let s = s.again().await;
    assert_eq!(s.names(), ["echo-1", "echo-2"]);
    assert!(echoes(&shop).await && echoes(&two).await);
    // One goes with its last part.
    assert!(s.forget("echo:1", "shop").await.ok);
    assert_eq!(s.names(), ["echo-1", "echo-2"]);
    assert!(s.forget("echo:1", "blog").await.ok);
    assert_eq!(s.names(), ["echo-2"]);
    assert!(!s.record().contains("echo:1"), "{}", s.record());
    assert!(!echoes(&shop).await);
    let r = s.forget("echo:1", "blog").await;
    assert_eq!(
        (r.code.as_str(), r.error.as_str()),
        (fault::NOT_FOUND, "no project uses a shared echo:1")
    );
    // And comes back.
    assert!(echoes(&s.ready("echo:1", "blog").await).await);
    s.end().await;
}

/// A client that writes without a pause to one container while others are added and taken out again and again: it reads
/// every word back, on one connection, and no word takes long.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adding_one_neither_closes_nor_holds_up_anothers_connections() {
    let s = daemon(&folder("writer")).await;
    let at = s.ready("echo:1", "shop").await;
    let (done, words) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU64::new(0)),
    );
    let writer = {
        let (done, words) = (done.clone(), words.clone());
        tokio::spawn(async move {
            let mut c = TcpStream::connect(&at).await.unwrap();
            let mut longest = Duration::ZERO;
            while !done.load(Ordering::SeqCst) {
                let n = words.fetch_add(1, Ordering::SeqCst).to_be_bytes();
                let mut back = [0u8; 8];
                let from = std::time::Instant::now();
                c.write_all(&n).await.unwrap();
                c.read_exact(&mut back).await.unwrap();
                assert_eq!(back, n);
                longest = longest.max(from.elapsed());
            }
            longest
        })
    };
    for _ in 0..5 {
        let before = words.load(Ordering::SeqCst);
        tokio::join!(
            s.ready("echo:2", "blog"),
            s.ready("echo:3", "blog"),
            s.ready("echo:4", "blog"),
        );
        for i in ["echo:2", "echo:3", "echo:4"] {
            assert!(s.forget(i, "blog").await.ok);
        }
        assert!(words.load(Ordering::SeqCst) > before);
    }
    done.store(true, Ordering::SeqCst);
    let longest = writer.await.unwrap();
    println!(
        "{} words, the longest took {longest:?}",
        words.load(Ordering::SeqCst)
    );
    assert!(longest < Duration::from_secs(1), "{longest:?}");
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_first_asks_for_one_image_add_it_once() {
    let s = daemon(&folder("once")).await;
    let (a, b, c, d, e, f) = tokio::join!(
        s.ready("echo:1", "a"),
        s.ready("echo:1", "b"),
        s.ready("echo:1", "c"),
        s.ready("echo:1", "a"),
        s.ready("echo:1", "b"),
        s.ready("echo:1", "c"),
    );
    assert!([b, c, d, e, f].iter().all(|x| *x == a));
    assert_eq!(s.names(), ["echo-1"]);
    assert_eq!(s.ran().len(), 3);
    // There is room for three.
    let r = s.call(Op::ShareJoin, s.ask("echo:1", "d")).await;
    assert!(r.error.contains("has room for 3 projects"), "{}", r.error);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_cannot_be_added_leaves_nothing_and_is_added_when_it_can_be() {
    let s = daemon(&folder("undo")).await;
    s.seen.broken.store(true, Ordering::SeqCst);
    let r = s.call(Op::ShareJoin, s.ask("echo:1", "shop")).await;
    assert_eq!(r.error, "the shared echo:1 is not available: it is broken");
    assert!(s.names().is_empty() && !s.record().contains("shop"));
    s.seen.broken.store(false, Ordering::SeqCst);
    s.ready("echo:1", "shop").await;
    s.end().await;
}

/// A daemon killed right after the record was written, and one killed when the last part had gone and the container had
/// not: the next one ends what was begun.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_after_the_record_is_finished_at_the_next_start() {
    let dir = folder("crash");
    std::fs::create_dir_all(&dir).unwrap();
    let parts = Parts::new(doze_fs::fs::RealFs, &dir, Limits::default());
    let who = |s: &str| {
        let d = dir.join("code").join(s);
        std::fs::create_dir_all(&d).unwrap();
        (s.to_owned(), d.to_string_lossy().into_owned())
    };
    let one = SharedImage::read("echo:1").unwrap();
    parts.enter(&one, None, who("shop")).await.unwrap();
    let empty = r#""echo-2": {"image": "echo:2", "parts": []}, "echo-1""#;
    let record = std::fs::read_to_string(dir.join("shares.json")).unwrap();
    std::fs::write(
        dir.join("shares.json"),
        record.replacen("\"echo-1\"", empty, 1),
    )
    .unwrap();
    let s = daemon(&dir).await;
    assert_eq!(s.names(), ["echo-1"]);
    assert!(!s.record().contains("echo:2"), "{}", s.record());
    assert!(echoes(&s.ready("echo:1", "shop").await).await);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_acts_name_it_by_its_image_and_off_outlives_the_daemon() {
    let s = daemon(&folder("acts")).await;
    let at = s.ready("echo:1", "shop").await;
    for op in [Op::Sleep, Op::Restart, Op::Off] {
        let r = s.act(op, "docker.io/library/echo:1").await;
        assert!(r.ok, "{op:?}: {}", r.error);
        assert_eq!(s.running("echo-1"), op == Op::Restart, "{op:?}");
    }
    let r = s.call(Op::ShareReady, s.ask("echo:1", "shop")).await;
    assert_eq!(
        (r.code.as_str(), r.error.as_str()),
        (
            fault::OFF,
            "the shared echo:1 is off; `doze containers on echo:1` turns it on"
        )
    );
    // A join is answered all the same: the project starts, and says the rest.
    assert!(s.call(Op::ShareJoin, s.ask("echo:1", "shop")).await.ok);
    assert!(!echoes(&at).await);
    let s = s.again().await;
    assert!(s.d.engine().get("echo-1").unwrap().off);
    assert!(!echoes(&at).await, "a connection wakes one that is off");
    assert!(s.act(Op::On, "echo-1").await.ok);
    assert!(echoes(&at).await);
    let s = s.again().await;
    assert!(!s.d.engine().get("echo-1").unwrap().off);
    // Every project's data: not before the volumes can be deleted.
    let r = s.act(Op::Reset, "echo:1").await;
    assert!(
        r.error.contains("cannot delete all the data"),
        "{}",
        r.error
    );
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_has_no_recipe_or_no_version_is_refused_and_recorded_nowhere() {
    let s = daemon(&folder("refused")).await;
    for (image, code, says) in [
        ("mysql:9", fault::NOT_FOUND, "It shares echo"),
        ("echo", fault::USAGE, "does not say which version"),
        ("", fault::USAGE, "is not an image"),
    ] {
        for op in [Op::ShareJoin, Op::ShareReady] {
            let r = s.call(op, s.ask(image, "shop")).await;
            assert_eq!(r.code, code, "{image}: {}", r.error);
            assert!(r.error.contains(says), "{image}: {}", r.error);
        }
    }
    assert_eq!(s.record(), "");
    s.end().await;
}

/// An app that is awake goes on asking at the address it was given. So a container that has projects comes back there or
/// not at all: with something else there, no other address is given out, which would leave the app to the stranger.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_that_projects_were_told_is_never_changed() {
    let s = daemon(&folder("port")).await;
    let at = s.ready("echo:1", "shop").await;
    let other = s.ready("echo:2", "shop").await;
    let record = s.record();
    let dir = s.stopped().await;
    let stranger = std::net::TcpListener::bind(&at).unwrap();
    let s = daemon(&dir).await;
    // The others are there.
    assert!(echoes(&other).await);
    assert_eq!(s.names(), ["echo-2"]);
    let port = at.rsplit_once(':').unwrap().1;
    for op in [Op::ShareJoin, Op::ShareReady, Op::ShareReset] {
        for project in ["shop", "blog"] {
            let r = s.call(op, s.ask("echo:1", project)).await;
            assert!(!r.ok && r.share.is_none(), "{op:?} {project}");
            if (op, project) != (Op::ShareReset, "blog") {
                let said = format!("its port {port} on 127.0.0.1 is held by");
                assert!(r.error.contains(&said), "{op:?} {project}: {}", r.error);
                assert!(
                    r.error.contains(&format!("(pid {})", std::process::id())),
                    "{}",
                    r.error
                );
            }
        }
    }
    assert_eq!(s.record(), record);
    // Gone: it comes back by itself, where it was.
    drop(stranger);
    for _ in 0..200 {
        if s.names().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(s.names(), ["echo-1", "echo-2"]);
    assert_eq!(s.ready("echo:1", "shop").await, at);
    assert!(echoes(&at).await);
    s.end().await;
}

/// Nobody else gets the port while the daemon has it: not asleep, not off, not between the two halves of a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_port_is_held_whatever_the_container_does() {
    let s = daemon(&folder("held")).await;
    let at = s.ready("echo:1", "shop").await;
    let (done, got) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU64::new(0)),
    );
    let thief = {
        let (at, done, got) = (at.clone(), done.clone(), got.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                if std::net::TcpListener::bind(&at).is_ok() {
                    got.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_micros(200));
            }
        })
    };
    for op in [
        Op::Sleep,
        Op::Restart,
        Op::Off,
        Op::On,
        Op::Restart,
        Op::Sleep,
    ] {
        assert!(s.act(op, "echo:1").await.ok, "{op:?}");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(s.call(Op::ShareReset, s.ask("echo:1", "shop")).await.ok);
    done.store(true, Ordering::SeqCst);
    thief.join().unwrap();
    assert_eq!(got.load(Ordering::SeqCst), 0);
    assert_eq!(s.told(Op::ShareJoin, "echo:1", "shop").await.address, at);
    s.end().await;
}

/// What the zone's resolver answers for `echo-1`.
fn resolved(dir: &Path) -> Option<Ipv4Addr> {
    let zone = Zone::given(&dir.join("home"), "shared", Addressing::Shared);
    zone.registry().resolve("echo-1.shared.doze")
}

/// Projects that were told a port while there were no names keep it when there are, and again when there are none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_told_without_names_outlives_names_coming_and_going() {
    let s = daemon(&folder("names")).await;
    let at = s.ready("echo:1", "shop").await;
    let dir = s.stopped().await;
    for names in [
        Addressing::Own,
        Addressing::Off,
        Addressing::Shared,
        Addressing::Own,
    ] {
        let s = daemon_with(&dir, names).await;
        assert_eq!(
            s.told(Op::ShareJoin, "echo:1", "shop").await.address,
            at,
            "{names:?}"
        );
        assert!(echoes(&at).await, "{names:?}");
        // One that was never told a port there, beside it.
        let blog = ShareAsk {
            no_names: false,
            ..s.ask("echo:1", "blog")
        };
        let blog = s.call(Op::ShareJoin, blog).await.share.unwrap().address;
        assert_eq!(
            blog.starts_with("echo-1.shared.doze:"),
            names != Addressing::Off,
            "{blog}"
        );
        s.stopped().await;
    }
}

/// The machine gave the container an address of its own, and does no longer: now its name leads to 127.0.0.1. The project
/// was told a port there without knowing it, and whoever has it would get the project's app.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_never_leads_to_a_stranger_on_loopback() {
    let dir = folder("stranger");
    let s = daemon_with(&dir, Addressing::Own).await;
    let by_name = |s: &Shared| ShareAsk {
        no_names: false,
        ..s.ask("echo:1", "shop")
    };
    let told = s
        .call(Op::ShareReady, by_name(&s))
        .await
        .share
        .unwrap()
        .address;
    let port = told.strip_prefix("echo-1.shared.doze:").unwrap().to_owned();
    assert_ne!(resolved(&dir), Some(Ipv4Addr::LOCALHOST));
    s.stopped().await;
    for left in ["with addresses of their own", "on 127.0.0.1"] {
        let stranger = std::net::TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
        let s = daemon_with(&dir, Addressing::Shared).await;
        let r = s.call(Op::ShareReady, by_name(&s)).await;
        assert!(
            r.error
                .contains(&format!("its port {port} on 127.0.0.1 is held by")),
            "{left}: {}",
            r.error
        );
        assert_ne!(resolved(&dir), Some(Ipv4Addr::LOCALHOST), "{left}");
        drop(stranger);
        assert_eq!(
            s.call(Op::ShareReady, by_name(&s))
                .await
                .share
                .unwrap()
                .address,
            told
        );
        assert_eq!(resolved(&dir), Some(Ipv4Addr::LOCALHOST));
        assert!(echoes(&format!("127.0.0.1:{port}")).await);
        // A daemon that stopped leaves no name that leads there.
        s.stopped().await;
        assert_eq!(resolved(&dir), None, "{left}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
