//! The client against the fixture daemon on a real socket, playing the Go fixture hubs' scripts: hello, unary calls
//! and their errors, refusals in words, multiplexing, logs, data actions. Streams are in `streams.rs`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{frame, script, start, start_with};
use doze_control::fixture::temp_socket;
use doze_control::*;
use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

#[test]
fn hello_then_status() {
    let Some(d) = start("shop") else { return };
    let conn = d.client().named("app").dial().unwrap();
    let snap = conn.snapshot().unwrap();
    assert_eq!(snap.stack, "shop");
    assert_eq!(snap.idle_timeout.to_std(), Duration::from_secs(300));
    assert_eq!(snap.instances.len(), d.status().instances.len());
    let first = &d.requests()[0];
    assert_eq!(
        first.hello,
        Some(Hello {
            proto: 2,
            client: "app".into(),
            doze: None
        })
    );
    assert!(d.client().available());
}

/// The daemon says which doze it runs in its hello, and an older daemon that says nothing reads as `None`: the field
/// the app's banner and `doze status` both judge.
#[test]
fn the_hello_says_which_doze_the_daemon_runs() {
    let Some(old) = start("shop") else { return };
    assert_eq!(old.client().dial().unwrap().daemon(), None);
    let build = Build {
        version: "v0.2.0".into(),
        protocol: 2,
        commit: "abc".into(),
    };
    let mut s = script("shop");
    s.build = Some(build.clone());
    let Some(d) = start_with("shop-build", s) else {
        return;
    };
    let conn = d.client().dial().unwrap();
    assert_eq!(conn.daemon(), Some(&build));
    let own = Build {
        version: "v0.3.0".into(),
        ..build
    };
    let sk = skew::daemon_skew(conn.daemon(), &own, "this doze's").unwrap();
    assert_eq!(
        sk.text,
        "This stack's daemon runs doze v0.2.0, older than this doze's v0.3.0"
    );
}

#[test]
fn errors_come_back_with_their_words_and_kind() {
    let mut s = script("shop");
    s.fail.push(fixture::Fail {
        key: "wake missing".into(),
        error: "instance \"missing\" is not declared".into(),
        code: "not_found".into(),
    });
    s.fail.push(fixture::Fail {
        key: "restart".into(),
        error: "no".into(),
        code: String::new(),
    });
    let Some(d) = start_with("errors", s) else {
        return;
    };
    let conn = d.client().dial().unwrap();
    let e = conn.run_verb(Verb::Wake, "missing").unwrap_err();
    assert_eq!(
        (e.to_string().as_str(), e.code()),
        (
            "instance \"missing\" is not declared",
            Some(fault::NOT_FOUND)
        )
    );
    assert_eq!(
        conn.run_verb(Verb::Restart, "api").unwrap_err().code(),
        None
    );
    let e = conn
        .call(Request {
            op: "frobnicate".into(),
            ..Request::default()
        })
        .unwrap_err();
    assert_eq!(e.to_string(), "unknown op: frobnicate");
    assert!(conn.run_verb(Verb::Wake, "api").is_ok());
}

/// A daemon from before the `share.` ops says so of itself in words that tell what to do; any other refusal is its own.
#[test]
fn a_daemon_that_does_not_know_a_share_op_is_said_to_be_another_doze() {
    let mut s = script("shop");
    for (key, error) in [
        ("share.join", "unknown op: share.join"),
        ("share.ready", "the shared db is off"),
    ] {
        s.fail.push(fixture::Fail {
            key: key.into(),
            error: error.into(),
            code: String::new(),
        });
    }
    let Some(d) = start_with("old-shared", s) else {
        return;
    };
    let conn = d.client().dial().unwrap();
    let said = |op| conn.share(op, ShareAsk::default()).unwrap_err().to_string();
    assert_eq!(
        said(Op::ShareJoin),
        "the shared containers are run by another version of doze, which does not know this request. Update doze to the newest version you have on this machine"
    );
    assert_eq!(said(Op::ShareReady), "the shared db is off");
    assert!(said(Op::ShareReset).contains("no response"));
    let asked = |op| {
        conn.share_ask(op, ShareAsk::default())
            .unwrap_err()
            .to_string()
    };
    assert_eq!(asked(Op::ShareJoin), said(Op::ShareJoin));
    assert_eq!(asked(Op::ShareReady), "the shared db is off");
}

/// Other settings are an answer to act on, not a failure: who uses it and what differs come with it.
#[test]
fn other_settings_are_handed_on_as_an_answer() {
    let why = "blog uses the shared container db with another command";
    let differs = ShareDiffers {
        projects: vec![ShareProject {
            name: "blog".into(),
            dir: "/code/blog".into(),
        }],
        settings: vec!["command".into()],
    };
    let mut s = script("shop");
    s.answers.push(fixture::Answer {
        op: "share.join".into(),
        response: Response {
            error: why.into(),
            code: fault::DIFFERS.into(),
            share: Some(ShareView {
                differs: Some(differs.clone()),
                ..ShareView::default()
            }),
            ..Response::default()
        },
        ..fixture::Answer::default()
    });
    let Some(d) = start_with("differs", s) else {
        return;
    };
    let conn = d.client().dial().unwrap();
    let got = conn.share_ask(Op::ShareJoin, ShareAsk::default()).unwrap();
    assert_eq!(got, ShareAnswer::Differs(differs, why.into()));
}

/// What a stack asks and is told, as it is written on the wire; and that what is told is never said in full.
#[test]
fn the_share_ops_are_written_so() {
    let project = ShareProject {
        name: "shop".into(),
        dir: "/code/shop".into(),
    };
    let ask = ShareAsk {
        project: project.clone(),
        name: "db".into(),
        settings: serde_json::json!({"environment": {"PASSWORD": "pa55word"}}),
        ..ShareAsk::default()
    };
    assert!(!format!("{ask:?}").contains("pa55word"));
    let line = |v: Vec<u8>| String::from_utf8(v).unwrap();
    assert_eq!(
        line(codec::encode(&Request::share(Op::ShareJoin, ask)).unwrap()),
        "{\"op\":\"share.join\",\"share\":{\"project\":{\"name\":\"shop\",\"dir\":\"/code/shop\"},\"name\":\"db\",\"settings\":{\"environment\":{\"PASSWORD\":\"pa55word\"}}}}\n"
    );
    let sub = Subscription {
        project: Some(project),
        ..Subscription::to(&[Topic::Instances])
    };
    assert_eq!(
        line(codec::encode(&Request::subscribe(&sub)).unwrap()),
        "{\"op\":\"subscribe\",\"topics\":[\"instances\"],\"share\":{\"project\":{\"name\":\"shop\",\"dir\":\"/code/shop\"}}}\n"
    );
    let told = Response {
        ok: true,
        share: Some(ShareView {
            address: "db.shared.doze:5432".into(),
            url: "db://shop:pa55word@db.shared.doze:5432".into(),
            made: "1f".into(),
            ..ShareView::default()
        }),
        ..Response::default()
    };
    let wire = line(codec::encode(&told).unwrap());
    assert_eq!(serde_json::from_str::<Response>(&wire).unwrap(), told);
    assert!(wire.contains("pa55word") && !format!("{told:?}").contains("pa55word"));
}

#[test]
fn an_old_or_newer_client_is_told_in_words() {
    let Some(d) = start("empty") else { return };
    for (hello, words) in [
        ("{\"op\":\"status\"}", "no protocol version"),
        ("{\"hello\":{\"proto\":3}}", "protocol 3"),
    ] {
        let mut s = doze_os::local::LocalStream::connect(d.path()).unwrap();
        writeln!(s, "{hello}").unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        let f: Frame = serde_json::from_str(&line).unwrap();
        assert!(
            f.error.contains(words) && f.error.contains("doze down"),
            "{}",
            f.error
        );
    }
}

#[test]
fn nothing_listening_is_a_connect_error() {
    let c = Client::socket(temp_socket("nobody"));
    assert!(!c.available());
    let e = c.dial().unwrap_err();
    assert!(matches!(e, Error::Connect(_)) && e.is_unreachable(), "{e}");
}

#[test]
fn one_connection_carries_a_stream_and_calls_at_once() {
    let Some(d) = start("shop") else { return };
    let conn = d.client().dial().unwrap();
    let stream = conn.subscribe(&Subscription::to(&[Topic::Stats])).unwrap();
    let handles: Vec<_> = (0..16)
        .map(|_| {
            let c = conn.clone();
            std::thread::spawn(move || c.snapshot().map(|s| s.stack))
        })
        .collect();
    for h in handles {
        assert_eq!(h.join().unwrap().unwrap(), "shop");
    }
    assert_eq!(frame(&stream).topic, "stats");
}

#[test]
fn logs_by_run_tail_and_name() {
    let Some(d) = start("crash") else { return };
    let conn = d.client().dial().unwrap();
    let all = conn
        .logs(&LogQuery {
            instance: "api".into(),
            ..LogQuery::default()
        })
        .unwrap();
    assert!(all.len() > 2);
    let tail = conn
        .logs(&LogQuery {
            instance: "api".into(),
            tail: 2,
            ..LogQuery::default()
        })
        .unwrap();
    assert_eq!(tail, all[all.len() - 2..]);
    let run = all.last().unwrap().run;
    let only = conn
        .logs(&LogQuery {
            instance: "api".into(),
            run,
            ..LogQuery::default()
        })
        .unwrap();
    assert!(!only.is_empty() && only.iter().all(|l| l.run == run));
    let e = conn
        .logs(&LogQuery {
            instance: "nope".into(),
            ..LogQuery::default()
        })
        .unwrap_err();
    assert_eq!(e.to_string(), "instance \"nope\" is not declared");
}

#[test]
fn admin_and_resources() {
    let mut s = script("modules");
    s.admin_result = "purged 3".into();
    let Some(d) = start_with("admin", s) else {
        return;
    };
    let conn = d.client().dial().unwrap();
    assert_eq!(
        conn.admin("queue", "purge", "orders", "").unwrap(),
        "purged 3"
    );
    assert_eq!(conn.resources("queue").unwrap(), (vec![], vec![]));
    let r = d.requests();
    let admin = r.iter().find(|r| r.op == "admin").unwrap();
    assert_eq!(
        (
            admin.db.as_str(),
            admin.action.as_str(),
            admin.resource.as_str()
        ),
        ("queue", "purge", "orders")
    );
}
