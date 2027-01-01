//! What the `share.` ops tell a project, and what they tell nobody.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::Daemon;
use crate::share::fake::{SECRET, daemon, folder, settings};
use doze_control::{Op, Request, ShareAsk, fault};
use std::collections::BTreeMap;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_wakes_nothing_and_ready_says_which_data() {
    let s = daemon(&folder("join")).await;
    let joined = s.told(Op::ShareJoin, "db", "shop").await;
    assert!(joined.address.starts_with("127.0.0.1:"));
    assert_eq!(joined.data, "");
    assert!(!s.running("db"));
    let ready = s.told(Op::ShareReady, "db", "shop").await;
    assert!(s.running("db"));
    assert_eq!(ready.address, joined.address);
    assert!(!ready.data.is_empty());
    assert_eq!(s.told(Op::ShareJoin, "db", "shop").await, ready);
    assert_eq!(s.view("db").await.data, ready.data);
    // Nothing holds it once the answer is given.
    assert_eq!(s.d.engine().get("db").unwrap().conns, 0);
    s.end().await;
}

/// The value of an `env` is in the record, which is its owner's alone, and nowhere else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn everybody_sees_who_uses_it_and_nobody_a_value_of_env() {
    let s = daemon(&folder("seen")).await;
    s.told(Op::ShareReady, "db", "shop").await;
    s.told(Op::ShareReady, "db", "blog").await;
    let mut said = Vec::new();
    for (path, value) in [("image", "echo:9"), ("env", "")] {
        let mut ask = s.ask("db", "shop");
        ask.settings["container"][path] = match path {
            "env" => serde_json::json!({"PASSWORD": "other-secret"}),
            _ => value.into(),
        };
        let r = s.call(Op::ShareReady, ask.clone()).await;
        assert_eq!(r.code, fault::DIFFERS);
        said.push(format!(
            "{r:?} {ask:?} {}",
            serde_json::to_string(&r).unwrap()
        ));
    }
    // One that no doze would send, with the value in the wrong place.
    let mut ask = s.ask("db", "shop");
    ask.settings["container"]["env"] = SECRET.into();
    let r = s.call(Op::ShareReady, ask).await;
    assert_eq!(r.code, fault::USAGE);
    said.push(r.error);
    let status = crate::unary::answer(&s.d, &Request::op(Op::Status)).await;
    let users: Vec<_> = status.instances[0]
        .used_by
        .iter()
        .map(|u| &u.name)
        .collect();
    assert_eq!(users, ["shop", "blog"]);
    said.push(serde_json::to_string(&status).unwrap());
    said.push(format!("{:?}", s.d));
    for said in said {
        assert!(
            !said.contains(SECRET) && !said.contains("other-secret"),
            "{said}"
        );
    }
    assert!(s.record().contains(SECRET));
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_says_the_same_and_changes_nothing() {
    let s = daemon(&folder("check")).await;
    let check = |ask: ShareAsk| ShareAsk { check: true, ..ask };
    let r = s.call(Op::ShareJoin, check(s.ask("db", "shop"))).await;
    assert!(r.ok, "{}", r.error);
    assert!(s.names().is_empty() && s.record().is_empty());
    let there = s.told(Op::ShareReady, "db", "shop").await;
    s.act(Op::Sleep, "db").await;
    let record = s.record();
    let mut other = s.ask("db", "blog");
    other.settings = settings("echo:2", s.port);
    let agreed = ShareAsk {
        change: true,
        ..other.clone()
    };
    let as_it_is = ShareAsk {
        settings: serde_json::Value::Null,
        ..s.ask("db", "blog")
    };
    for (ask, code) in [
        (s.ask("db", "blog"), ""),
        (other, fault::DIFFERS),
        (agreed, ""),
        (as_it_is, fault::NOT_A_USER),
        (s.ask("d b", "blog"), fault::USAGE),
    ] {
        let r = s.call(Op::ShareReady, check(ask.clone())).await;
        assert_eq!(r.code, code, "{}", r.error);
        if r.ok {
            assert_eq!(r.share.as_ref(), Some(&there));
        }
        assert_eq!(s.record(), record);
        assert!(!s.running("db"));
        if !r.ok {
            assert_eq!(s.call(Op::ShareJoin, ask).await, r, "meant, it is the same");
        }
    }
    assert_eq!(s.names(), ["db"]);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_late_is_asked_for_again() {
    let s = daemon(&folder("late")).await;
    let mut ask = s.ask("db", "shop");
    ask.settings = settings("late:1", s.port);
    let r = s.call(Op::ShareReady, ask.clone()).await;
    assert_eq!(r.code, fault::STARTING, "{}", r.error);
    assert!(r.error.contains("port 5432 does not listen"), "{}", r.error);
    assert!(s.running("db"));
    // Its address is known all the same.
    let told = s.call(Op::ShareJoin, ask).await.share.unwrap();
    assert!(told.address.starts_with("127.0.0.1:"));
    s.end().await;
}

/// Between two tries its engine names a command of a stack's own daemon, and knows nothing of the data.
#[test]
fn why_it_did_not_start_names_what_helps_in_any_folder() {
    let held = "db failed; the next try is in 5s (`doze restart db` tries now): exited (1)";
    let said = super::not_started("db", held, None);
    assert!(
        said.contains("`doze containers restart db` tries now"),
        "{said}"
    );
    let cut = "the first start of db was not finished\nfix: `doze up --as-is <name>`";
    let said = super::not_started("db", held, Some(cut.to_owned()));
    assert_eq!(said, format!("the shared container db: {cut}"));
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
    let r = crate::unary::answer(&own, &Request::share(Op::ShareJoin, s.ask("db", "shop"))).await;
    assert_eq!(r.code, fault::USAGE);
    assert!(r.error.contains("shares nothing"), "{}", r.error);
    s.end().await;
}
