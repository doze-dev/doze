//! What the `share.` ops tell a project, and what they tell nobody.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::Daemon;
use crate::share::fake::{daemon, folder};
use doze_control::{Op, Request, ShareAsk, fault};
use doze_engine::Cause;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_wakes_nothing_and_ready_makes_the_part() {
    let s = daemon(&folder("join")).await;
    let joined = s.told(Op::ShareJoin, "echo:1", "shop").await;
    let at = &joined.address;
    assert!(at.starts_with("127.0.0.1:"));
    assert_eq!(joined.url, format!("echo://shop@{at}/1"));
    assert_eq!(joined.made, "");
    assert!(!s.running("echo-1") && s.ran().is_empty());
    let ready = s.told(Op::ShareReady, "echo:1", "shop").await;
    assert!(s.running("echo-1"));
    assert_eq!(ready.url, joined.url);
    assert!(!ready.made.is_empty());
    assert_eq!(s.ran(), ["make STACK=shop"]);
    // Nothing holds it once the answer is given.
    assert_eq!(s.d.engine().get("echo-1").unwrap().conns, 0);
    s.end().await;
}

/// What a password must never be in: the status everybody may ask for, the journal, an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn everybody_sees_who_uses_it_and_nobody_the_password() {
    let s = daemon(&folder("seen")).await;
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut heard = s.d.engine().events();
    let keep = events.clone();
    let listening = tokio::spawn(async move {
        while let Ok(e) = heard.recv().await {
            crate::lock(&keep).push(e);
        }
    });
    let shop = s.told(Op::ShareReady, "echo:1", "shop").await;
    s.seen.denies.store(true, Ordering::SeqCst);
    let r = s.call(Op::ShareReady, s.ask("echo:1", "blog")).await;
    assert_eq!(
        r.error,
        "the shared echo:1 could not be made ready for blog: its setup ended with code 1: denied: PASSWORD=***"
    );
    let status = crate::unary::answer(&s.d, &Request::op(Op::Status)).await;
    let echo = &status.instances[0];
    let used: Vec<_> = echo
        .used_by
        .iter()
        .map(|u| (u.stack.as_str(), u.made))
        .collect();
    assert_eq!(used, [("shop", true), ("blog", false)]);
    assert_eq!(echo.used_by[1].why, r.error);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let events = crate::lock(&events).clone();
    let kinds: Vec<_> = events
        .iter()
        .filter(|e| e.kind.as_str().starts_with("share."))
        .map(|e| (e.kind.as_str(), e.detail.split(':').next().unwrap()))
        .collect();
    assert_eq!(kinds, [("share.made", "shop"), ("share.failed", "blog")]);
    let record: serde_json::Value = serde_json::from_str(&s.record()).unwrap();
    let parts = record["echo-1"]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    for p in parts {
        let secret = p["password"].as_str().unwrap();
        assert_eq!(secret.len(), 32);
        for said in [
            serde_json::to_string(&status).unwrap(),
            format!("{events:?}"),
            format!("{shop:?} {r:?} {:?}", s.d),
        ] {
            assert!(!said.contains(secret), "{said}");
        }
    }
    listening.abort();
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_is_the_askers_own_and_another_works_on() {
    let s = daemon(&folder("reset")).await;
    let shop = s.told(Op::ShareReady, "echo:1", "shop").await;
    let blog = s.told(Op::ShareReady, "echo:1", "blog").await;
    s.d.engine().stop("echo-1", Cause::Command).await.unwrap();
    s.ran();
    let again = s.told(Op::ShareReset, "echo:1", "shop").await;
    assert_eq!(again.url, shop.url);
    assert!(!again.made.is_empty() && again.made != shop.made);
    assert_eq!(s.ran(), ["drop STACK=shop", "make STACK=shop"]);
    let after = s.told(Op::ShareReady, "echo:1", "shop").await;
    assert!(after.made == again.made && s.ran().is_empty());
    // Another folder that says it is shop.
    let ask = ShareAsk {
        dir: s.ask("echo:1", "blog").dir,
        ..s.ask("echo:1", "shop")
    };
    let r = s.call(Op::ShareReset, ask).await;
    assert!(
        r.error
            .contains("the shared echo:1 already keeps data for a stack called"),
        "{}",
        r.error
    );
    let r = s.call(Op::ShareReset, s.ask("echo:1", "wiki")).await;
    assert_eq!(r.error, "wiki has nothing in the shared echo:1");
    assert!(s.ran().is_empty());
    let gone = s.forget("echo:1", "shop").await.share.unwrap();
    assert_eq!((gone.url.as_str(), gone.made.as_str()), ("", ""));
    assert_eq!(s.ran(), ["drop STACK=shop"]);
    assert_eq!(s.told(Op::ShareReady, "echo:1", "blog").await, blog);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_late_leaves_the_part_wanted() {
    let s = daemon(&folder("late")).await;
    let r = s.call(Op::ShareReady, s.ask("late:1", "shop")).await;
    assert_eq!(r.code, fault::STARTING, "{}", r.error);
    assert!(r.error.contains("port 5432 does not listen"), "{}", r.error);
    assert!(s.running("late-1") && s.ran().is_empty());
    let used = s.d.inner.parts.as_ref().unwrap().used_by("late-1");
    assert_eq!((used[0].made, used[0].why.as_str()), (false, ""));
    // Its address is known all the same.
    let told = s.told(Op::ShareJoin, "late:1", "shop").await;
    assert!(told.url.starts_with("late://127.0.0.1:"));
    // Its data cannot be deleted for one project alone.
    let r = s.call(Op::ShareReset, s.ask("late:1", "shop")).await;
    assert!(
        r.error
            .contains("cannot delete one project's data in the shared late:1"),
        "{}",
        r.error
    );
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_program_that_does_not_say_who_it_is_and_another_daemon_are_refused() {
    let s = daemon(&folder("who")).await;
    let r = crate::unary::answer(&s.d, &Request::op(Op::ShareJoin)).await;
    assert_eq!(r.code, fault::USAGE);
    assert!(r.error.contains("who asks"), "{}", r.error);
    let own = Daemon::at(
        s.d.engine().clone(),
        BTreeMap::new(),
        crate::StackInfo::default(),
        s.dir.join("own.sock"),
    );
    let r = crate::unary::answer(
        &own,
        &Request::share(Op::ShareJoin, s.ask("echo:1", "shop")),
    )
    .await;
    assert_eq!(r.code, fault::USAGE);
    assert!(r.error.contains("shares nothing"), "{}", r.error);
    s.end().await;
}
