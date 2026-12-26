//! A stop of a container that is not to run, against the scripted engine: it is over before the next start of that
//! container, or it is not made. What takes time in an engine is held back here, so nothing depends on luck.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// Long for what does not wait.
const A_WHILE: Duration = Duration::from_millis(300);

fn images(has: bool) -> Value {
    let one = json!({"digest": format!("sha256:{}", "b".repeat(64)), "references": ["postgres:17"],
        "platform": {"os": "linux", "architecture": "arm64"}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1});
    let all: Vec<Value> = has.then_some(one).into_iter().collect();
    json!({"ok": {"images": all}})
}

/// An engine with db's container, asleep, whose pulls go on until they are pushed.
pub(super) fn engine_with(dir: &Path, image: bool) -> FakeEngine {
    let made = made(OURS, "shop-db", &ours());
    start(
        dir,
        &[
            always("container.inspect", &made),
            always("image.list", &images(image)),
            json!({"on": "image.pull", "repeat": true, "frames": [{"ok": {"done": {}}}]})
                .to_string(),
            always("volume.list", &volumes(&[data(&[OURS])])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("container.create", &made),
        ],
    )
}

async fn until(what: impl Fn() -> bool) {
    let waits = async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), waits)
        .await
        .unwrap();
}

/// Turned off and on again while the engine still stops it: the start comes after the stop. It came in the middle, and
/// the stop then ended what had just started ("stopped by doze stack while it was starting").
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_waits_for_the_stop_that_was_decided_before_it() {
    let s = Scratch::new("stopstart");
    let (_d, e, p) = daemon(&s.0, DB);
    let fake = engine_with(&s.0, true);
    let there = engine::found(&p.socket, &p.want).unwrap().unwrap();
    *crate::lock(&p.ready) = Some(engine::Prepared {
        id: there.id,
        private: Default::default(),
    });
    e.set_off("db", true).await.unwrap();
    p.heard(Seen::Asleep);
    fake.hold("container.stop");
    let stops = {
        let (e, p) = (e.clone(), p.clone());
        tokio::spawn(async move { align(&e, &[p], "db", false).await })
    };
    until(|| !asked(&fake, "container.stop").is_empty()).await;
    e.set_off("db", false).await.unwrap();
    let starts = {
        let (p, ctx) = (p.clone(), e.ctx_for("db"));
        tokio::spawn(async move { p.plan(&ctx).await.map(drop) })
    };
    tokio::time::sleep(A_WHILE).await;
    assert!(!starts.is_finished(), "started while it is being stopped");
    fake.let_go("container.stop");
    stops.await.unwrap();
    starts.await.unwrap().unwrap();
    assert_eq!(asked(&fake, "container.stop").len(), 1);
}

/// The settings changed while the image of the ones before was still on its way: its container is not made any more, in
/// the place of the one that runs by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_image_of_settings_that_are_gone_makes_no_container() {
    let s = Scratch::new("latepull");
    let (d, _e, p) = daemon(&s.0, DB);
    let fake = engine_with(&s.0, false);
    let pulls = {
        let p = p.clone();
        tokio::spawn(async move { p.make_ready().await })
    };
    until(|| fake.open("image.pull") == 1).await;
    d.inner.containers.add(planner(&s.0, DB)).await;
    fake.answer(&always("image.list", &images(true))).unwrap();
    let image = &images(true)["ok"]["images"][0];
    let mut ready = image.clone();
    ready["step"] = "ready".into();
    ready["event"] = "pull".into();
    ready["seq"] = 1.into();
    ready["at_ms"] = 1.into();
    fake.push("image.pull", &json!({"event": ready}));
    fake.push("image.pull", &json!({"end": {}}));
    let made = pulls.await.unwrap();
    for op in ["container.stop", "container.remove", "container.create"] {
        assert!(asked(&fake, op).is_empty(), "{op}, for {made:?}");
    }
    assert!(made.unwrap_err().contains("changed"));
}
