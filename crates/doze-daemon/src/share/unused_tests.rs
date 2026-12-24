//! When it ends by itself, and what somebody who comes at that moment is told.
#![allow(clippy::unwrap_used)]

use crate::share::answer::Ending;
use crate::share::fake::{Shared, daemon_of, echoes, folder};
use crate::share::{Limits, connected};
use doze_bind::Addressing;
use doze_control::{Op, Request, ShareAsk, Subscription, Topic, fault};
use std::sync::Arc;
use std::time::{Duration, Instant};

const UNUSED: Duration = Duration::from_millis(400);

async fn shared(tag: &str, unused: Duration) -> Shared {
    let limits = Limits {
        start: Duration::ZERO,
        unused,
        ..Limits::default()
    };
    daemon_of(&folder(tag), Addressing::Off, limits, Arc::default()).await
}

fn stream(s: &Shared, project: &str) -> Request {
    Request::subscribe(&Subscription {
        project: Some(s.project(project)),
        ..Subscription::to(&[Topic::Instances])
    })
}

/// Whether it ends within twice the time it waits for.
async fn ends(s: &Shared) -> bool {
    tokio::time::timeout(UNUSED * 2, super::unused(&s.d))
        .await
        .is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_ends_only_when_nobody_used_it_for_the_whole_time() {
    let s = shared("unused", UNUSED).await;
    let at = s.ready("db", "shop").await;
    assert!(!ends(&s).await, "one is awake");
    s.act(Op::Sleep, "db").await;
    let project = connected(&s.d, &stream(&s, "shop")).unwrap();
    assert!(project.is_some());
    assert!(!ends(&s).await, "a project is connected");
    drop(project);
    let record = s.record();
    // Asked again and again, each time before the time is over.
    let begun = Instant::now();
    let asks = async {
        while begun.elapsed() < UNUSED * 3 {
            tokio::time::sleep(UNUSED / 4).await;
            s.told(Op::ShareJoin, "db", "shop").await;
        }
        Instant::now()
    };
    let (last, ()) = tokio::join!(asks, super::unused(&s.d));
    assert!(last.elapsed() >= UNUSED - Duration::from_millis(50));
    // As `share.stop` ends it: what changes something is told to ask the next one, and what is on the record stays.
    let r = s.call(Op::ShareJoin, s.ask("db", "blog")).await;
    assert_eq!(r.code, fault::LEAVING);
    assert_eq!(connected(&s.d, &stream(&s, "blog")).err(), Some(Ending));
    assert!(!echoes(&at).await);
    assert!(s.act(Op::Status, "").await.ok);
    assert_eq!(s.record(), record);
    tokio::time::timeout(Duration::from_secs(5), s.d.left())
        .await
        .unwrap();
    let s = s.again().await;
    assert!(echoes(&at).await, "the next one has it, at its port");
    s.end().await;
}

/// Asks and streams that come without a pause, so that some come in the very moment it ends: each is done and on the
/// record, or refused; and a project that got its stream has a daemon that stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_comes_as_it_ends_is_served_or_told() {
    let mut told = 0;
    for round in 0..40u32 {
        let s = shared(&format!("unused-race{round}"), Duration::from_micros(200)).await;
        let ask = |n: u32| {
            let ask = ShareAsk {
                settings: serde_json::Value::Null,
                ..s.ask("db", &format!("p{n}"))
            };
            Request::share(Op::ShareKeep, ask)
        };
        let asks = async {
            for n in 0.. {
                tokio::time::sleep(Duration::from_micros(u64::from(round * 13 % 400))).await;
                let done = s.d.inner.door.enter();
                let r = crate::unary::answer(&s.d, &ask(n)).await;
                assert!(done.is_none() || r.ok, "inside, and refused: {}", r.error);
                if !r.ok {
                    assert_eq!(r.code, fault::LEAVING);
                    return true;
                }
            }
            false
        };
        let streams = async {
            loop {
                tokio::time::sleep(Duration::from_micros(u64::from(round * 7 % 300))).await;
                let Ok(open) = connected(&s.d, &stream(&s, "shop")) else {
                    return;
                };
                tokio::time::sleep(Duration::from_micros(300)).await;
                assert!(
                    s.d.inner.door.enter().is_some(),
                    "it ended with a project there"
                );
                drop(open);
                tokio::time::sleep(Duration::from_micros(500)).await;
            }
        };
        let all = async { tokio::join!(super::unused(&s.d), asks, streams).1 };
        let refused = tokio::time::timeout(Duration::from_secs(20), all).await;
        told += u32::from(refused.unwrap());
        s.end().await;
    }
    assert_eq!(told, 40);
}
