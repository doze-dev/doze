//! What a project recalls fills in what the record does not say, and nothing else.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::fake::{daemon, echoes, folder};
use super::*;
use doze_control::{Op, ShareAsk};

fn recalled(address: &str) -> Recalled {
    Recalled::of(address, &BTreeMap::new())
}

/// A port that is free now.
fn free() -> u16 {
    doze_engine::ports::free_port().unwrap()
}

#[test]
fn only_an_address_doze_tells_is_one() {
    let name = recalled("db.shared.doze:5433");
    assert_eq!((name.here.main, name.named.main), (None, Some(5433)));
    let here = recalled("127.0.0.1:40001");
    assert_eq!((here.here.main, here.named.main), (Some(40001), None));
    for nothing in [
        "",
        "db.example.com:5432",
        "10.0.0.1:5432",
        "127.0.0.1",
        "127.0.0.1:0",
        "127.0.0.1:x",
        "db.shared.doze:99999",
    ] {
        assert_eq!(recalled(nothing), Recalled::default(), "{nothing}");
    }
}

#[test]
fn the_record_comes_first_and_no_port_is_taken_from_another() {
    let (known, others) = (free(), free());
    let mut users = Users::from([
        ("db".to_owned(), Shared::default()),
        (
            "other".to_owned(),
            Shared {
                port: Some(others),
                ..Shared::default()
            },
        ),
    ]);
    let at = |port: u16| recalled(&format!("127.0.0.1:{port}"));
    at(others).fill(&mut users, "db", true);
    assert_eq!(users["db"].port, None, "the other's");
    at(known).fill(&mut users, "db", true);
    assert_eq!(users["db"].port, Some(known));
    at(free()).fill(&mut users, "db", true);
    assert_eq!(users["db"].port, Some(known), "the record's");
    at(known).fill(&mut users, "gone", true);
    assert!(!users.contains_key("gone"));
}

/// One made for this ask waits for its port, as after a crash; one that others use is not moved to a port a program has.
#[test]
fn a_port_that_a_program_has_now() {
    let held = std::net::TcpListener::bind((doze_bind::LOOPBACK, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    for (made, want) in [(true, Some(port)), (false, None)] {
        let mut users = Users::from([("db".to_owned(), Shared::default())]);
        recalled(&format!("127.0.0.1:{port}")).fill(&mut users, "db", made);
        assert_eq!(users["db"].port, want);
    }
}

/// The record was deleted while a project ran whose apps have another port than the container's own: the container is there
/// again, and at the port of a second project that then asks as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_the_record_gone_it_is_back_where_its_apps_ask() {
    let dir = folder("recalled");
    let s = daemon(&dir).await;
    let was = format!("127.0.0.1:{}", free());
    let ask = |project: &str| ShareAsk {
        was: was.clone(),
        ..s.ask("db", project)
    };
    for project in ["shop", "market"] {
        let r = s.call(Op::ShareJoin, ask(project)).await;
        assert_eq!(r.share.unwrap().address, was, "{project}: {}", r.error);
    }
    assert_eq!(s.ready("db", "shop").await, was);
    assert!(echoes(&was).await);
    let users: Vec<String> = s
        .view("db")
        .await
        .used_by
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(users, ["shop", "market"]);
    s.end().await;
}
