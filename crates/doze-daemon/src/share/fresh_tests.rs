//! New data: who is let in, when, and after a stop at any moment.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::gate::Gates;
use crate::share::fake::{Seen, daemon_of, echoes, echoes_datagram, folder};
use crate::share::judge::Agreed;
use crate::share::judge::Wanted;
use crate::share::shares::{Data, Limits};
use doze_bind::Addressing;
use doze_control::{Op, Request, Subscription, Topic};
use doze_engine::Engine;
use doze_fs::sim::{Cut, DataCut, NameCut, SimFs};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

const LONG: Limits = Limits {
    answer: Duration::from_secs(30),
    start: Duration::ZERO,
    again: Duration::from_millis(10),
    unused: Duration::from_secs(600),
};

fn p(name: &str) -> ShareProject {
    ShareProject {
        name: name.into(),
        dir: format!("/code/{name}"),
    }
}

#[test]
fn who_is_waited_for() {
    let connected =
        |all: &[&str]| -> BTreeMap<String, usize> { all.iter().map(|n| (p(n).dir, 1)).collect() };
    let all = ["a", "b"];
    let shared = |quiet: Option<&[&str]>| Shared {
        projects: all.iter().map(|n| p(n)).collect(),
        shut: quiet.map(|q| Shut {
            quiet: q.iter().map(|n| p(n).dir).collect(),
        }),
        ..Shared::default()
    };
    // Who has answered, who is connected, whether it is just started; and who is waited for.
    type Case<'a> = (Option<&'a [&'a str]>, &'a [&'a str], bool, &'a [&'a str]);
    let cases: [Case<'_>; 7] = [
        (None, &["a", "b"], true, &[]),
        (Some(&[]), &["a", "b"], false, &["a", "b"]),
        (Some(&["a"]), &["a", "b"], false, &["b"]),
        (Some(&["a", "b"]), &["a", "b"], true, &[]),
        // One that is not connected has nothing awake, but right after the start it may not be there yet.
        (Some(&[]), &["b"], false, &["b"]),
        (Some(&[]), &["b"], true, &["a", "b"]),
        // Somebody connected who does not use it.
        (Some(&[]), &["c"], false, &[]),
    ];
    for (quiet, there, starting, want) in cases {
        let waits = waited_for(&shared(quiet), &connected(there), starting);
        let names: Vec<&str> = waits.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, want, "{quiet:?} {there:?} {starting}");
    }
}

async fn until(what: &str, mut is: impl FnMut() -> bool) {
    for _ in 0..500 {
        if is() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    unreachable!("not in 5 s: {what}");
}

/// It is awake, and its data was looked at. A connection is cut off as soon as the gate shuts, before the new id is known.
async fn wakes(s: &crate::share::fake::Shared) {
    let cause = doze_engine::Cause::Dependency("test".into());
    s.d.engine().wake("db", cause).await.unwrap();
}

/// A connection on its way to a container that is made again reaches the new one as soon as that listens, which is before
/// anybody here looked at its data. So they are cut off before it starts, with an end and not a reset, also when nobody
/// opens the gate for the new data yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_was_connected_to_the_container_before_does_not_reach_the_next_one() {
    let s = daemon_of(&folder("before"), Addressing::Off, LONG, Arc::default()).await;
    let at = s.ready("db", "shop").await;
    let mut old = client(&at).await;
    assert!(s.act(Op::Sleep, "db").await.ok);
    assert!(served(&mut old).await);
    s.seen.deaf.store(true, Ordering::SeqCst);
    s.shares().starts("db", "another".into());
    let end = tokio::time::timeout(Duration::from_secs(2), old.read(&mut [0u8; 2])).await;
    assert!(matches!(end, Ok(Ok(0))), "{end:?}");
    s.end().await;
}

async fn client(at: &str) -> tokio::net::TcpStream {
    let mut c = tokio::net::TcpStream::connect(at).await.unwrap();
    assert!(served(&mut c).await);
    c
}

async fn served(c: &mut tokio::net::TcpStream) -> bool {
    let mut back = [0u8; 2];
    c.write_all(b"hi").await.is_ok() && c.read_exact(&mut back).await.is_ok()
}

/// Nothing ends a connection to a container that is the same: not that it starts, for this connection or for another one,
/// nor that its process here is started again beside it. (The echo outlives each start here, as a container does that is
/// taken up again.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_of_the_same_container_ends_no_connection() {
    let s = daemon_of(&folder("same"), Addressing::Off, LONG, Arc::default()).await;
    let at = s.ready("db", "shop").await;
    let mut all = vec![client(&at).await];
    for op in [Op::Sleep, Op::Restart, Op::Sleep] {
        assert!(s.act(op, "db").await.ok);
        // Many at once: one wakes it, the others wait for the same start.
        let (a, b, c) = tokio::join!(client(&at), client(&at), client(&at));
        all.extend([a, b, c]);
        // It was awake already for this one.
        all.push(client(&at).await);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    for (n, c) in all.iter_mut().enumerate() {
        assert!(served(c).await, "connection {n}");
    }
    s.end().await;
}

/// The whole exchange, seen from the projects: the new id is there before anybody gets in, those who were connected are
/// cut off, and the last answer opens it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_gets_in_before_each_connected_project_has_answered() {
    let s = daemon_of(&folder("fresh"), Addressing::Off, LONG, Arc::default()).await;
    let at = s.ready("db", "shop").await;
    s.ready("db", "blog").await;
    s.ready("db", "away").await;
    let old = s.shares().data("db");
    let shop = s.shares().connected(&s.project("shop"));
    let _blog = s.shares().connected(&s.project("blog"));
    let _other = s.shares().connected(&s.project("wiki"));
    let mut events = s.d.engine().events();
    let sessions = tokio::net::TcpStream::connect(&at).await.unwrap();
    assert!(s.act(Op::Sleep, "db").await.ok);
    drop(sessions);
    s.seen.emptied("db");
    // What wakes it is a connection: it is cut off itself.
    assert!(!echoes(&at).await);
    wakes(&s).await;
    let new = s.shares().data("db");
    assert!(new != old && s.record().contains(&new));
    let view = s.view("db").await;
    assert_eq!(view.data, new);
    assert_eq!(view.waits_for, [s.project("shop"), s.project("blog")]);
    let mut ready = Box::pin(s.call(Op::ShareReady, s.ask("db", "blog")));
    let soon = Duration::from_millis(100);
    assert!(tokio::time::timeout(soon, &mut ready).await.is_err());
    // An answer for the old data, one twice, and one of a project that is not waited for.
    s.quiet("db", "shop", &old).await;
    for project in ["blog", "blog", "wiki"] {
        s.quiet("db", project, &new).await;
    }
    assert_eq!(s.view("db").await.waits_for, [s.project("shop")]);
    assert!(!echoes(&at).await);
    assert!(tokio::time::timeout(soon, &mut ready).await.is_err());
    s.quiet("db", "shop", &new).await;
    let told = ready.as_mut().await.share.unwrap();
    drop(ready);
    assert_eq!(
        (told.data, told.address.as_str()),
        (new.clone(), at.as_str())
    );
    assert!(echoes(&at).await);
    let mut kinds = Vec::new();
    while let Ok(e) = events.try_recv() {
        kinds.push(e.kind.as_str());
    }
    assert!(kinds.contains(&"share.new") && !kinds.contains(&"share.late"));
    // The same again; this time shop goes instead of answering, and blog answers.
    s.act(Op::Sleep, "db").await;
    s.seen.emptied("db");
    assert!(!echoes(&at).await);
    wakes(&s).await;
    s.quiet("db", "blog", &s.shares().data("db")).await;
    assert!(!echoes(&at).await);
    drop(shop);
    until("open", || s.shares().gates().is_open("db")).await;
    assert!(echoes(&at).await);
    s.end().await;
}

/// The container `db` for TCP and UDP, ready once for shop, and asleep; and where it is.
async fn by_both(tag: &str) -> (crate::share::fake::Shared, String) {
    let s = daemon_of(&folder(tag), Addressing::Off, LONG, Arc::default()).await;
    let mut ask = s.ask("db", "shop");
    ask.settings["protocol"] = "both".into();
    let r = s.call(Op::ShareReady, ask).await;
    assert!(r.ok, "{}", r.error);
    let at = r.share.unwrap().address;
    assert!(echoes(&at).await && echoes_datagram(&at).await);
    assert!(s.act(Op::Sleep, "db").await.ok);
    (s, at)
}

/// It is not ready in its time and runs on: connections are tried there from then on, but not on new data before the
/// project has answered for it. After that they are, though it is still late.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_gets_in_to_new_data_in_one_that_is_late_either() {
    let (s, at) = by_both("late-new").await;
    let _shop = s.shares().connected(&s.project("shop"));
    s.seen.late.store(true, Ordering::SeqCst);
    s.seen.emptied("db");
    let mut events = s.d.engine().events();
    // The first one starts it. The next ones find it running, and late.
    for n in 0..3 {
        assert!(!echoes(&at).await, "connection {n}");
        assert!(!echoes_datagram(&at).await, "datagram {n}");
    }
    let view = s.view("db").await;
    assert!(s.running("db") && view.last_error.contains("not ready within"));
    assert_eq!(view.waits_for, [s.project("shop")]);
    s.quiet("db", "shop", &s.shares().data("db")).await;
    until("open", || s.shares().gates().is_open("db")).await;
    assert!(echoes(&at).await && echoes_datagram(&at).await);
    assert!(s.view("db").await.last_error.contains("not ready within"));
    // Ready after all, with the data everybody knows by now.
    let mut on = client(&at).await;
    s.seen.late.store(false, Ordering::SeqCst);
    let late = || s.d.engine().get("db").unwrap().last_error;
    until("ready", || late().is_empty()).await;
    assert!(served(&mut on).await && echoes(&at).await);
    let mut new = 0;
    while let Ok(e) = events.try_recv() {
        new += usize::from(e.kind.as_str() == "share.new");
    }
    assert_eq!(new, 1);
    s.end().await;
}

/// The data is what everybody knows: one that is late takes connections as soon as its time is over, and nobody is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_late_with_the_same_data_shuts_nobody_out() {
    let (s, at) = by_both("late-same").await;
    let _shop = s.shares().connected(&s.project("shop"));
    s.seen.late.store(true, Ordering::SeqCst);
    // Who starts it hears that it is late.
    assert!(!echoes(&at).await && s.running("db"));
    let soon = Duration::from_millis(400);
    let both = async { echoes(&at).await && echoes_datagram(&at).await };
    assert_eq!(tokio::time::timeout(soon, both).await, Ok(true));
    assert!(s.view("db").await.waits_for.is_empty());
    s.end().await;
}

/// Emptied again before all have answered for the first time: those answers are for nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_resets_close_together_ask_twice() {
    let s = daemon_of(&folder("twice"), Addressing::Off, LONG, Arc::default()).await;
    let at = s.ready("db", "shop").await;
    s.ready("db", "blog").await;
    let _shop = s.shares().connected(&s.project("shop"));
    let _blog = s.shares().connected(&s.project("blog"));
    let mut ids = Vec::new();
    for _ in 0..2 {
        s.act(Op::Sleep, "db").await;
        s.seen.emptied("db");
        assert!(!echoes(&at).await);
        wakes(&s).await;
        ids.push(s.shares().data("db"));
        s.quiet("db", "shop", &ids[ids.len() - 1]).await;
    }
    s.quiet("db", "blog", &ids[0]).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!echoes(&at).await);
    assert_eq!(s.view("db").await.waits_for, [s.project("blog")]);
    s.quiet("db", "blog", &ids[1]).await;
    until("open", || s.shares().gates().is_open("db")).await;
    s.end().await;
}

/// A project that does not answer holds the others up only so long, and is named; one that connects in the middle is
/// waited for as well, and one that comes for the first time is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_does_not_answer_is_named_in_the_journal() {
    let limits = Limits {
        answer: Duration::from_millis(600),
        ..LONG
    };
    let s = daemon_of(
        &folder("late-answer"),
        Addressing::Off,
        limits,
        Arc::default(),
    )
    .await;
    let at = s.ready("db", "shop").await;
    s.ready("db", "blog").await;
    let _shop = s.shares().connected(&s.project("shop"));
    s.act(Op::Sleep, "db").await;
    let mut events = s.d.engine().events();
    s.seen.emptied("db");
    assert!(!echoes(&at).await);
    wakes(&s).await;
    let sub = Subscription {
        project: Some(s.project("blog")),
        ..Subscription::to(&[Topic::Instances])
    };
    let blog = crate::share::connected(&s.d, &Request::subscribe(&sub)).unwrap();
    assert!(blog.is_some());
    assert!(s.call(Op::ShareJoin, s.ask("db", "wiki")).await.ok);
    let _wiki = s.shares().connected(&s.project("wiki"));
    assert_eq!(
        s.view("db").await.waits_for,
        [s.project("shop"), s.project("blog")]
    );
    until("open", || s.shares().gates().is_open("db")).await;
    assert!(echoes(&at).await && s.view("db").await.waits_for.is_empty());
    let mut late = String::new();
    while let Ok(e) = events.recv().await {
        if e.kind.as_str() == "share.late" {
            late = e.detail;
            break;
        }
    }
    assert_eq!(late, "shop and blog");
    // The app and the CLI say no project, and are not waited for.
    let app = Request::subscribe(&Subscription::to(&[Topic::Instances]));
    assert!(crate::share::connected(&s.d, &app).unwrap().is_none());
    s.end().await;
}

/// Data deleted while no daemon ran, or before it was looked at: the projects connect again a moment after the start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn right_after_the_start_those_on_the_record_are_waited_for() {
    let limits = Limits {
        start: Duration::from_secs(3),
        ..LONG
    };
    let seen: Arc<Seen> = Arc::default();
    let dir = folder("start");
    let s = daemon_of(&dir, Addressing::Off, limits, seen.clone()).await;
    let at = s.ready("db", "shop").await;
    s.ready("db", "blog").await;
    s.stopped().await;
    seen.emptied("db");
    let s = daemon_of(&dir, Addressing::Off, limits, seen).await;
    assert!(!echoes(&at).await);
    wakes(&s).await;
    assert_eq!(s.view("db").await.waits_for.len(), 2);
    // shop is back, blog is not running.
    let _shop = s.shares().connected(&s.project("shop"));
    tokio::time::sleep(limits.start).await;
    assert_eq!(s.view("db").await.waits_for, [s.project("shop")]);
    assert!(!echoes(&at).await);
    s.quiet("db", "shop", &s.shares().data("db")).await;
    until("open", || s.shares().gates().is_open("db")).await;
    s.end().await;
}

/// It cannot be told whether the data is new: nobody gets in, a project is told why, and it goes on by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn while_nobody_can_tell_the_data_nobody_gets_in() {
    let s = daemon_of(&folder("deaf"), Addressing::Off, LONG, Arc::default()).await;
    let at = s.ready("db", "shop").await;
    s.act(Op::Sleep, "db").await;
    s.seen.deaf.store(true, Ordering::SeqCst);
    assert!(!echoes(&at).await && !echoes(&at).await);
    assert_eq!(
        s.shares().why_shut("db"),
        "it cannot be told which data the shared container db has: the engine does not answer"
    );
    s.seen.deaf.store(false, Ordering::SeqCst);
    until("open", || s.shares().gates().is_open("db")).await;
    assert!(echoes(&at).await);
    s.end().await;
}

/// Nobody is waited for, and the disk does not take that it opens: whoever asks is told what the disk said.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_that_cannot_be_written_is_the_reason_that_is_said() {
    use std::os::unix::fs::PermissionsExt as _;
    let s = daemon_of(&folder("full"), Addressing::Off, LONG, Arc::default()).await;
    let at = s.ready("db", "shop").await;
    let shop = s.shares().connected(&s.project("shop"));
    s.act(Op::Sleep, "db").await;
    s.seen.emptied("db");
    wakes(&s).await;
    assert!(
        s.shares()
            .why_shut("db")
            .contains("before shop stopped what uses it")
    );
    let may = |mode| std::fs::set_permissions(&s.dir, std::fs::Permissions::from_mode(mode));
    may(0o500).unwrap();
    drop(shop);
    let why = || s.shares().why_shut("db");
    until("said", || why().contains("could not be written to")).await;
    assert!(why().contains("ermission denied"), "{}", why());
    assert!(!echoes(&at).await);
    may(0o700).unwrap();
    until("open", || s.shares().gates().is_open("db")).await;
    assert!(echoes(&at).await && !why().contains("written"));
    s.end().await;
}

/// Data that says what it is told to.
#[derive(Debug, Default)]
struct Says(Mutex<String>);

impl Data for Says {
    fn data(&self) -> Result<String, String> {
        Ok(self.0.lock().unwrap().clone())
    }
}

/// One daemon's life over the disk `fs`.
async fn starts(fs: &SimFs, says: &Arc<Says>, e: &Engine) -> Shares<SimFs> {
    let s = Shares::new(fs.clone(), Path::new("/s"), LONG);
    s.attach(e, &Gates::default());
    s.put("db", says.clone());
    s.began();
    s.started("db").await;
    s
}

/// Two projects are there, the data is deleted, both answer. `said` is who has said so.
async fn story(fs: &SimFs, says: &Arc<Says>, e: &Engine, said: &AtomicBool) {
    let s = starts(fs, says, e).await;
    let connected = [s.connected(&p("shop")), s.connected(&p("blog"))];
    *says.0.lock().unwrap() = "d2".into();
    s.started("db").await;
    let _ = s.quiet(p("shop"), "db".into(), "d2".into()).await;
    said.store(true, Ordering::SeqCst);
    let _ = s.quiet(p("blog"), "db".into(), "d2".into()).await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    drop(connected);
    s.take("db");
}

/// A record with two projects, over data that never was looked at.
fn begun() -> (SimFs, Arc<Says>) {
    let fs = SimFs::new();
    fs.create_dir(Path::new("/s")).unwrap();
    fs.sync_dir(Path::new("/")).unwrap();
    let says = Arc::new(Says(Mutex::new("d1".into())));
    let s = Shares::new(fs.clone(), Path::new("/s"), LONG);
    for project in ["shop", "blog"] {
        let w = Wanted {
            name: "db".into(),
            settings: serde_json::from_value(crate::share::fake::settings("db:1", 1)).ok(),
            project: p(project),
            change: Agreed::No,
            unseen: Vec::new(),
            recalled: crate::share::recalled::Recalled::default(),
        };
        // Their folders are not there, which is another test's business.
        let of = w.clone();
        s.0.store
            .change(|users| Ok(crate::share::judge::judge(users, &of, &|_| false)))
            .unwrap()
            .unwrap();
    }
    (fs, says)
}

/// The daemon stopped, or the power cut, after every single operation of the disk: the next one lets nobody in to data
/// that both have not answered for, whatever the record says, and with their answers it does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopped_at_any_operation_nobody_gets_in_too_early() {
    let dir = folder("cuts");
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::builder("s", &dir).build().unwrap();
    let whole = {
        let (fs, says) = begun();
        let before = fs.ops();
        story(&fs, &says, &e, &AtomicBool::new(false)).await;
        fs.ops() - before
    };
    assert!(whole > 15, "{whole}");
    let cuts = [
        None,
        Some((DataCut::Drop, NameCut::Durable)),
        Some((DataCut::Keep, NameCut::Volatile)),
        Some((DataCut::Pages, NameCut::Random)),
    ];
    for ops in 0..=whole {
        for how in cuts {
            let (fs, says) = begun();
            fs.halt_after(ops);
            let said = AtomicBool::new(false);
            story(&fs, &says, &e, &said).await;
            let fs = match how {
                Some((data, names)) => fs.power_cut(Cut {
                    data,
                    names,
                    seed: ops,
                }),
                None => fs.process_restart(),
            };
            let at = format!("after {ops} of {whole}, {how:?}");
            let s = Shares::new(fs, Path::new("/s"), LONG);
            s.attach(&e, &Gates::default());
            let _there = [s.connected(&p("shop")), s.connected(&p("blog"))];
            let had = s.of("db", |s| (s.data.clone(), s.shut.clone())).unwrap();
            s.put("db", says.clone());
            s.began();
            s.started("db").await;
            assert_eq!(s.data("db"), "d2", "{at}");
            tokio::time::sleep(Duration::from_millis(2)).await;
            let both = had.0 == "d2" && had.1.as_ref().is_none_or(|s| s.quiet.len() == 2);
            // A first look that never was written down: nobody was told any data.
            let first = had.0.is_empty();
            let open = s.gates().is_open("db");
            assert!(!open || both || first, "{at}: open with {had:?}");
            for project in ["shop", "blog"] {
                s.quiet(p(project), "db".into(), "d2".into()).await.unwrap();
            }
            until(&at, || s.gates().is_open("db")).await;
            s.take("db");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
