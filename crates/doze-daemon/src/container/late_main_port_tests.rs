//! A container that is late, and another of its ports opens before its main one.
#![allow(clippy::unwrap_used)]

use super::truth::{Heard, Seen};
use super::truth_run::hear;
use super::unopened_run::tests::{engine, planner};
use doze_engine::Engine;
use doze_engine::ready::{Late, Readiness};
use std::time::Duration;

fn late(why: &str) -> Heard {
    Heard {
        late: Some(Late {
            why: why.into(),
            setting_up: true,
        }),
        ..Heard::from(Seen::Late)
    }
}

#[tokio::test]
async fn a_late_start_ends_with_the_main_port_and_the_engine_is_asked_as_before() {
    let dir = std::env::temp_dir().join(format!("dzlm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = planner(&dir);
    let e = Engine::builder("shop", dir.join("home/projects/shop"))
        .home(dir.join("home"))
        .build()
        .unwrap();
    let web: &[u16] = &[15672];
    let fake = engine(&dir, &[web, web, &[5672, 15672]]);
    let still = |known: &Option<Late>| {
        let wait = p.late_now(known.clone());
        tokio::time::timeout(Duration::from_millis(50), wait)
    };

    let first = late("ports 5672 and 15672 do not listen");
    p.heard(first.clone());
    hear(&e, &p).await;
    let known = still(&first.late).await.unwrap();
    assert_eq!(known.as_ref().unwrap().why, "port 5672 does not listen");
    assert_eq!(p.seen(), Seen::Late);
    // The connection to the engine was lost meanwhile, and nothing of before is known.
    p.heard(Seen::Unknown);
    hear(&e, &p).await;
    assert!(still(&known).await.is_err(), "it still waits");
    assert!(!fake.ops().contains(&"container.ready".to_owned()));

    hear(&e, &p).await;
    assert_eq!(p.late_now(known).await, None);
    let asked = fake.seen();
    let asked: Vec<_> = asked
        .iter()
        .filter(|l| l.contains("container.ready"))
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked.iter().all(|l| !l.contains(r#""probe":"port""#)),
        "not for every port: {asked:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
