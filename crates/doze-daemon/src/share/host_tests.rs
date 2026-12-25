//! Shared containers added to a running daemon and taken out of it: by whom, in what order, and what the others' clients
//! notice.
#![allow(clippy::unwrap_used)]

use crate::names::Zone;
use crate::share::fake::{SECRET, Shared, daemon, daemon_with, echoes, folder, settings};
use crate::share::host::AGAIN;
use crate::share::store::Users;
use doze_bind::Addressing;
use doze_control::{Op, ShareAsk, fault};
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_is_there_from_the_first_ask_until_it_is_deleted() {
    let s = daemon(&folder("life")).await;
    assert!(s.names().is_empty(), "it starts with none");
    let shop = s.ready("db", "shop").await;
    assert!(echoes(&shop).await);
    // Another project that says the same name: the same container.
    assert_eq!(s.ready("db", "blog").await, shop);
    // The same settings under another name: another container, at another port.
    let two = s.ready("analytics", "shop").await;
    assert_ne!(two, shop);
    assert!(echoes(&two).await);
    assert_eq!(s.names(), ["analytics", "db"]);
    // The next daemon has them where they were, before anybody asks.
    let s = s.again().await;
    assert_eq!(s.names(), ["analytics", "db"]);
    assert!(echoes(&shop).await && echoes(&two).await);
    // A project that has no shared block any more. The other uses it on; the one that nobody uses stays too.
    s.keeps("shop", &[]).await;
    let r = s.act(Op::Remove, "db").await;
    assert_eq!(r.code, fault::IN_USE);
    assert!(r.error.starts_with("blog uses the shared"), "{}", r.error);
    assert!(echoes(&shop).await && echoes(&two).await);
    // Until a person deletes it.
    let r = s.act(Op::Remove, "analytics").await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(s.names(), ["db"]);
    assert!(!s.record().contains("analytics") && !echoes(&two).await);
    let r = s.act(Op::Remove, "analytics").await;
    assert_eq!(r.code, fault::NOT_FOUND);
    // And back, on the first ask.
    assert!(echoes(&s.ready("analytics", "blog").await).await);
    s.end().await;
}

/// A client that writes without a pause to one container while others are added and taken out again and again: it reads
/// every word back, on one connection, and no word takes long.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adding_one_neither_closes_nor_holds_up_anothers_connections() {
    let s = daemon(&folder("writer")).await;
    let at = s.ready("db", "shop").await;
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
            s.ready("b", "blog"),
            s.ready("c", "blog"),
            s.ready("d", "blog"),
        );
        s.keeps("blog", &[]).await;
        for name in ["b", "c", "d"] {
            assert!(s.act(Op::Remove, name).await.ok);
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
async fn many_first_asks_for_one_name_add_it_once() {
    let s = daemon(&folder("once")).await;
    let (a, b, c, d, e, f) = tokio::join!(
        s.ready("db", "a"),
        s.ready("db", "b"),
        s.ready("db", "c"),
        s.ready("db", "a"),
        s.ready("db", "b"),
        s.ready("db", "c"),
    );
    assert!([b, c, d, e, f].iter().all(|x| *x == a));
    assert_eq!(s.names(), ["db"]);
    assert_eq!(s.view("db").await.used_by.len(), 3);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_cannot_be_added_leaves_nothing_and_is_added_when_it_can_be() {
    let s = daemon(&folder("undo")).await;
    s.seen.broken.store(true, Ordering::SeqCst);
    let r = s.call(Op::ShareJoin, s.ask("db", "shop")).await;
    assert!(r.error.contains("it is broken"), "{}", r.error);
    assert!(s.names().is_empty() && !s.record().contains("shop"));
    s.seen.broken.store(false, Ordering::SeqCst);
    s.ready("db", "shop").await;
    s.end().await;
}

/// A daemon killed right after the record was written: the next one ends what was begun.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_after_the_record_is_finished_at_the_next_start() {
    let s = daemon(&folder("crash")).await;
    let port = s.port;
    let shop = s.project("shop");
    let dir = s.stopped().await;
    let users: Users = serde_json::from_value(serde_json::json!({
        "db": {"settings": settings("echo:1", port), "projects": [shop]},
    }))
    .unwrap();
    std::fs::write(
        dir.join("shares.json"),
        serde_json::to_string(&users).unwrap(),
    )
    .unwrap();
    let s = daemon(&dir).await;
    assert_eq!(s.names(), ["db"]);
    assert!(echoes(&s.ready("db", "shop").await).await);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_acts_go_by_name_and_off_outlives_the_daemon() {
    let s = daemon(&folder("acts")).await;
    let at = s.ready("db", "shop").await;
    for op in [Op::Sleep, Op::Restart, Op::Off] {
        let r = s.act(op, "db").await;
        assert!(r.ok, "{op:?}: {}", r.error);
        assert_eq!(s.running("db"), op == Op::Restart, "{op:?}");
    }
    let r = s.call(Op::ShareReady, s.ask("db", "shop")).await;
    assert_eq!(
        (r.code.as_str(), r.error.as_str()),
        (
            fault::OFF,
            "the shared container db is off; `doze containers on db` turns it on"
        )
    );
    // A join is answered all the same: the project starts, and says the rest.
    assert!(s.call(Op::ShareJoin, s.ask("db", "shop")).await.ok);
    assert!(!echoes(&at).await);
    let s = s.again().await;
    assert!(s.d.engine().get("db").unwrap().off);
    assert!(!echoes(&at).await, "a connection wakes one that is off");
    assert!(s.act(Op::On, "db").await.ok);
    assert!(echoes(&at).await);
    let s = s.again().await;
    assert!(!s.d.engine().get("db").unwrap().off);
    s.end().await;
}

/// The last project of a container writes other settings: it is made again with them, at the same port, which nobody
/// else gets meanwhile. With the volumes it had its data is the same; with others it is new.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_change_when_nobody_else_uses_it_or_a_person_agreed() {
    let s = daemon(&folder("change")).await;
    let first = s.told(Op::ShareReady, "db", "shop").await;
    let mut ask = s.ask("db", "shop");
    ask.settings = settings("echo:2", s.port);
    let thief = Thief::at(&first.address);
    let r = s.call(Op::ShareReady, ask.clone()).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(r.share.unwrap(), first, "its volumes are the same");
    assert!(s.record().contains("echo:2") && echoes(&first.address).await);
    // blog uses it too: refused, and nothing is stopped.
    let mut client = TcpStream::connect(&first.address).await.unwrap();
    assert!(one_word(&mut client).await);
    let blog = ShareAsk {
        settings: settings("echo:2", s.port),
        ..s.ask("db", "blog")
    };
    assert!(s.call(Op::ShareJoin, blog).await.ok);
    ask.settings = settings("echo:3", s.port);
    let record = s.record();
    for op in [Op::ShareJoin, Op::ShareReady] {
        let r = s.call(op, ask.clone()).await;
        assert_eq!(r.code, fault::DIFFERS);
        let differs = r.share.unwrap().differs.unwrap();
        assert_eq!(differs.settings, ["image"]);
        assert_eq!(differs.projects, [s.project("blog")]);
        assert!(r.error.contains("shared_name"), "{}", r.error);
    }
    assert_eq!(s.record(), record);
    assert!(one_word(&mut client).await, "a refusal cuts nobody off");
    // A person agreed. It has another volume now, so its data is new.
    ask.change = true;
    ask.settings["container"]["volumes"][0]["name"] = "other".into();
    let changed = s.call(Op::ShareJoin, ask.clone()).await;
    assert!(changed.ok, "{}", changed.error);
    let told = s.call(Op::ShareReady, ask).await.share.unwrap();
    assert_eq!(told.address, first.address);
    assert!(told.data != first.data && !told.data.is_empty());
    assert!(!one_word(&mut client).await, "it was made again");
    assert_eq!(thief.got(), 0);
    // blog runs on with it as it is, until its next start says its own settings.
    let as_it_is = ShareAsk {
        settings: serde_json::Value::Null,
        ..s.ask("db", "blog")
    };
    assert!(s.call(Op::ShareReady, as_it_is).await.ok);
    let r = s.call(Op::ShareJoin, s.ask("db", "blog")).await;
    assert_eq!(r.code, fault::DIFFERS);
    s.end().await;
}

/// Somebody came after the question was asked, so it is asked again, and nothing was changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_does_not_cover_who_joined_after_the_question() {
    let s = daemon(&folder("since")).await;
    s.ready("db", "shop").await;
    let asked = |agreed, change, image| ShareAsk {
        settings: settings(image, s.port),
        change,
        agreed,
        ..s.ask("db", "blog")
    };
    let shown = s.call(Op::ShareJoin, asked(None, false, "echo:2")).await;
    let shown = shown.share.unwrap().differs;
    s.ready("db", "wiki").await;
    let record = s.record();
    let r = s.call(Op::ShareJoin, asked(shown, true, "echo:2")).await;
    assert_eq!(r.code, fault::DIFFERS);
    let now = r.share.unwrap().differs.unwrap();
    assert_eq!(now.projects, [s.project("shop"), s.project("wiki")]);
    assert_eq!(s.record(), record);
    let r = s
        .call(Op::ShareJoin, asked(Some(now), true, "echo:2"))
        .await;
    assert!(r.ok, "{}", r.error);
    assert!(s.record().contains("echo:2"));
    s.end().await;
}

/// A volume of another name: the refusal and the check say that what is in the old one is not seen any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_names_the_volumes_it_loses_sight_of() {
    let s = daemon(&folder("sight")).await;
    s.ready("db", "shop").await;
    let mut ask = s.ask("db", "shop");
    ask.settings["container"]["volumes"][0]["name"] = "store".into();
    ask.check = true;
    let alone = s.call(Op::ShareJoin, ask.clone()).await.share.unwrap();
    s.ready("db", "blog").await;
    let r = s.call(Op::ShareJoin, ask).await;
    let differs = r.share.unwrap().differs.unwrap();
    for unseen in [alone.unseen, differs.unseen] {
        let [one] = unseen.as_slice() else {
            panic!("{unseen:?}");
        };
        assert_eq!(
            (one.volume.as_str(), one.name.as_str(), one.path.as_str()),
            ("shared.db.data", "data", "/data")
        );
    }
    let kept = s.call(Op::ShareJoin, s.ask("db", "blog")).await;
    assert!(kept.share.unwrap().unseen.is_empty());
    s.end().await;
}

/// New settings that cannot be run leave the container as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_that_fails_is_taken_back() {
    let s = daemon(&folder("unchanged")).await;
    let at = s.ready("db", "shop").await;
    let record = s.record();
    let mut ask = s.ask("db", "shop");
    ask.settings = settings("echo:2", s.port);
    s.seen.broken.store(true, Ordering::SeqCst);
    let r = s.call(Op::ShareReady, ask.clone()).await;
    assert!(!r.ok && r.error.contains("it is broken"), "{}", r.error);
    assert_eq!(s.record(), record);
    assert!(echoes(&at).await);
    ask.settings["container"]["volumes"][0]["path"] = "data".into();
    let r = s.call(Op::ShareReady, ask).await;
    assert_eq!(r.code, fault::USAGE);
    assert!(!r.error.contains(SECRET), "{}", r.error);
    s.end().await;
}

/// An app that is awake goes on asking at the address it was given. So a container that has projects comes back there or
/// not at all: with something else there, no other address is given out, which would leave the app to the stranger.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_that_projects_were_told_is_never_changed() {
    let s = daemon(&folder("port")).await;
    let at = s.ready("db", "shop").await;
    let other = s.ready("other", "shop").await;
    let record = s.record();
    let dir = s.stopped().await;
    let stranger = std::net::TcpListener::bind(&at).unwrap();
    let s = daemon(&dir).await;
    // The others are there.
    assert!(echoes(&other).await);
    assert_eq!(s.names(), ["other"]);
    let port = at.rsplit_once(':').unwrap().1;
    for op in [Op::ShareJoin, Op::ShareReady] {
        for project in ["shop", "blog"] {
            for check in [false, true] {
                let ask = ShareAsk {
                    check,
                    ..s.ask("db", project)
                };
                let r = s.call(op, ask).await;
                assert!(!r.ok && r.share.is_none(), "{op:?} {project}");
                for said in [
                    format!("its port {port} on 127.0.0.1 is held by"),
                    format!("(pid {})", std::process::id()),
                ] {
                    assert!(r.error.contains(&said), "{op:?} {project}: {}", r.error);
                }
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
    assert_eq!(s.names(), ["db", "other"]);
    assert_eq!(s.ready("db", "shop").await, at);
    assert!(echoes(&at).await);
    s.end().await;
}

/// Who has the port is looked up once, however often it is tried by itself, and again when somebody asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_holds_a_port_is_looked_up_once_and_for_whoever_asks() {
    let s = daemon(&folder("holder")).await;
    let at = s.ready("db", "shop").await;
    let dir = s.stopped().await;
    let stranger = std::net::TcpListener::bind(&at).unwrap();
    let s = daemon(&dir).await;
    let looked = || {
        let host = s.d.inner.host.as_ref().unwrap();
        crate::lock(&host.held).get("db").map(|h| h.looked)
    };
    let first = looked().unwrap();
    let still = || ShareAsk {
        settings: serde_json::Value::Null,
        ..s.ask("db", "shop")
    };
    // By itself it was tried by now, and a project looked whether it is there again.
    tokio::time::sleep(AGAIN + Duration::from_millis(500)).await;
    assert!(!s.call(Op::ShareJoin, still()).await.ok);
    assert_eq!(looked(), Some(first));
    assert!(!s.call(Op::ShareReady, still()).await.ok);
    let second = looked().unwrap();
    assert!(second > first);
    // A crowd is told one answer.
    for _ in 0..5 {
        assert!(!s.call(Op::ShareReady, still()).await.ok);
    }
    assert_eq!(looked(), Some(second));
    // Free again, it is there for whoever asks, however long the next try by itself would be.
    drop(stranger);
    assert_eq!(s.ready("db", "shop").await, at);
    assert_eq!(looked(), None);
    s.end().await;
}

/// The only project that uses it may move it; with another one it stays where that one was told it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn its_only_project_can_move_it() {
    let mut s = daemon(&folder("moves")).await;
    let port = |at: &str| at.rsplit_once(':').unwrap().1.parse::<u16>().unwrap();
    let first = s.ready("db", "shop").await;
    s.port = doze_engine::ports::free_port().unwrap();
    let second = s.ready("db", "shop").await;
    assert_eq!(port(&second), s.port);
    assert!(echoes(&second).await && !echoes(&first).await);
    s.ready("db", "blog").await;
    let stays = s.port;
    s.port = doze_engine::ports::free_port().unwrap();
    let ask = ShareAsk {
        change: true,
        ..s.ask("db", "shop")
    };
    let r = s.call(Op::ShareReady, ask).await;
    assert_eq!(port(&r.share.unwrap().address), stays);
    assert!(echoes(&second).await);
    s.end().await;
}

/// It tries to have an address again and again.
struct Thief {
    done: Arc<AtomicBool>,
    trying: std::thread::JoinHandle<u64>,
}

impl Thief {
    fn at(at: &str) -> Thief {
        let (at, done) = (at.to_owned(), Arc::new(AtomicBool::new(false)));
        let ends = done.clone();
        let trying = std::thread::spawn(move || {
            let mut got = 0;
            while !ends.load(Ordering::SeqCst) {
                got += u64::from(std::net::TcpListener::bind(&at).is_ok());
                std::thread::sleep(Duration::from_micros(200));
            }
            got
        });
        Thief { done, trying }
    }

    /// How many times it had it.
    fn got(self) -> u64 {
        self.done.store(true, Ordering::SeqCst);
        self.trying.join().unwrap()
    }
}

/// One word there and back.
async fn one_word(c: &mut TcpStream) -> bool {
    let mut back = [0u8; 2];
    c.write_all(b"hi").await.is_ok() && c.read_exact(&mut back).await.is_ok()
}

/// Nobody else gets the port while the daemon has it: not asleep, not off, not between the two halves of a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_port_is_held_whatever_the_container_does() {
    let s = daemon(&folder("held")).await;
    let at = s.ready("db", "shop").await;
    let thief = Thief::at(&at);
    for op in [
        Op::Sleep,
        Op::Restart,
        Op::Off,
        Op::On,
        Op::Restart,
        Op::Sleep,
    ] {
        assert!(s.act(op, "db").await.ok, "{op:?}");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(thief.got(), 0);
    assert_eq!(s.told(Op::ShareJoin, "db", "shop").await.address, at);
    s.end().await;
}

/// What the zone's resolver answers for `db`.
fn resolved(dir: &Path) -> Option<Ipv4Addr> {
    let zone = Zone::given(&dir.join("home"), "shared", Addressing::Shared);
    zone.registry().resolve("db.shared.doze")
}

/// Projects that were told a port while there were no names keep it when there are, and again when there are none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_told_without_names_outlives_names_coming_and_going() {
    let s = daemon(&folder("names")).await;
    let at = s.ready("db", "shop").await;
    let dir = s.stopped().await;
    for names in [
        Addressing::Own,
        Addressing::Off,
        Addressing::Shared,
        Addressing::Own,
    ] {
        let s = daemon_with(&dir, names).await;
        assert_eq!(
            s.told(Op::ShareJoin, "db", "shop").await.address,
            at,
            "{names:?}"
        );
        assert!(echoes(&at).await, "{names:?}");
        // One that was never told a port there, beside it.
        let blog = ShareAsk {
            no_names: false,
            ..s.ask("db", "blog")
        };
        let blog = s.call(Op::ShareJoin, blog).await.share.unwrap().address;
        assert_eq!(
            blog.starts_with("db.shared.doze:"),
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
        ..s.ask("db", "shop")
    };
    let told = s
        .call(Op::ShareReady, by_name(&s))
        .await
        .share
        .unwrap()
        .address;
    let port = told.strip_prefix("db.shared.doze:").unwrap().to_owned();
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
