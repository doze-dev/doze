//! A container's readiness on the wire: the view's `ready`, which an older engine does not send, the op that waits
//! for it, and the two labels that say what is probed and for how long.
#![allow(clippy::unwrap_used)] // WHY: a test of fixed lines

use doze_containers_proto::control::{
    ContainerView, Op, ReadyAsk, ReadyProbe, ReadyState, ReadyView, Request, parse_ready_within,
};
use doze_containers_proto::wire::{decode, encode};
use doze_containers_proto::{ErrorCode, Fault, labels};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn container_ready_reads_as_documented() {
    let ready = Request {
        id: 9,
        op: Op::ContainerReady {
            container: "shop-db".into(),
            by: None,
        },
    };
    let text = r#"{"id":9,"op":"container.ready","container":"shop-db"}"#;
    assert_eq!(line(&ready), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap(), ready);
    // How it is to be judged, the engine's defaults named by leaving a field out.
    for (by, said) in [
        (ReadyAsk::default(), r#"{}"#),
        (
            ReadyAsk {
                probe: Some(ReadyProbe::Log("up".into()).label()),
                within_ms: Some(90_000),
            },
            r#"{"probe":"log:up","within_ms":90000}"#,
        ),
    ] {
        let asked = Request {
            id: 9,
            op: Op::ContainerReady {
                container: "shop-db".into(),
                by: Some(by),
            },
        };
        let text =
            format!(r#"{{"id":9,"op":"container.ready","container":"shop-db","by":{said}}}"#);
        assert_eq!(line(&asked), text);
        assert_eq!(decode::<Request>(text.as_bytes()).unwrap(), asked);
    }
    // What a client checks for to know an engine from before the op: `invalid`, naming it.
    let unknown: Result<Request, Fault> = decode(br#"{"id":5,"op":"container.readied"}"#);
    assert_eq!(unknown.unwrap_err().code, ErrorCode::Invalid);
}

#[test]
fn ready_is_absent_from_an_older_engine_and_read_back_from_a_newer_one() {
    let digest = format!("sha256:{}", "cd".repeat(32));
    let old = format!(
        r#"{{"id":"a","name":"db","image":"postgres","image_digest":"{digest}","phase":"running","created_ms":1,"request":{{}},"sleep":{{"rule":"default"}}}}"#
    );
    let view: ContainerView = decode(old.as_bytes()).unwrap();
    assert_eq!(view.ready, None);
    assert!(!line(&view).contains("ready"), "{}", line(&view));
    let starting = ContainerView {
        ready: Some(ReadyView {
            state: ReadyState::Starting,
            probe: "port 5432".into(),
            within_ms: 60_000,
            took_ms: None,
            why: None,
            setting_up: false,
        }),
        ..view.clone()
    };
    let text = line(&starting);
    assert!(
        text.ends_with(r#""ready":{"state":"starting","probe":"port 5432","within_ms":60000}}"#),
        "{text}"
    );
    assert_eq!(decode::<ContainerView>(text.as_bytes()).unwrap(), starting);
    let late = ReadyView {
        state: ReadyState::NotReady,
        probe: "port 5432".into(),
        within_ms: 60_000,
        took_ms: None,
        why: Some("port 5432 did not listen within 60 s".into()),
        setting_up: true,
    };
    assert_eq!(
        line(&late),
        r#"{"state":"not-ready","probe":"port 5432","within_ms":60000,"why":"port 5432 did not listen within 60 s","setting_up":true}"#
    );
    assert_eq!(decode::<ReadyView>(line(&late).as_bytes()).unwrap(), late);
    let ready = ReadyView {
        state: ReadyState::Ready,
        took_ms: Some(1840),
        why: None,
        setting_up: false,
        ..late
    };
    assert_eq!(
        line(&ready),
        r#"{"state":"ready","probe":"port 5432","within_ms":60000,"took_ms":1840}"#
    );
}

#[test]
fn every_probe_reads_back_from_its_own_label() {
    assert_eq!(labels::READY, "dev.doze.ready");
    assert_eq!(labels::READY_WITHIN, "dev.doze.ready-within");
    let all = [
        (ReadyProbe::Port, "port"),
        (ReadyProbe::Health, "health"),
        (
            ReadyProbe::Exec(vec!["pg_isready".into(), "-U".into(), "a b".into()]),
            r#"exec:["pg_isready","-U","a b"]"#,
        ),
        (
            ReadyProbe::Http {
                port: None,
                path: "/healthz".into(),
            },
            "http:/healthz",
        ),
        (
            ReadyProbe::Http {
                port: Some(8080),
                path: "/".into(),
            },
            "http:8080/",
        ),
        (
            ReadyProbe::Log("ready: to accept".into()),
            "log:ready: to accept",
        ),
    ];
    for (probe, label) in all {
        assert_eq!(probe.label(), label);
        assert_eq!(ReadyProbe::parse(label).unwrap(), probe, "{label}");
    }
}

#[test]
fn a_label_written_by_hand_is_read_and_a_wrong_one_is_refused_with_the_forms() {
    assert_eq!(ReadyProbe::parse("tcp").unwrap(), ReadyProbe::Port);
    // Not a JSON list: the container's shell runs it.
    assert_eq!(
        ReadyProbe::parse("exec:pg_isready -U app").unwrap(),
        ReadyProbe::Exec(vec![
            "/bin/sh".into(),
            "-c".into(),
            "pg_isready -U app".into()
        ])
    );
    for wrong in [
        "",
        "ports",
        "port:5432",
        "exec:",
        "exec:  ",
        "exec:[]",
        "exec:[\"\"]",
        "exec:[1]",
        "http:healthz",
        "http:0/",
        "http:99999/",
        "log:",
        "health:now",
    ] {
        assert!(ReadyProbe::parse(wrong).is_err(), "{wrong:?} was read");
    }
    assert!(
        ReadyProbe::parse("ports")
            .unwrap_err()
            .contains("port, health, exec:COMMAND, http:[PORT]/PATH or log:TEXT")
    );
    assert_eq!(
        ReadyProbe::Exec(vec!["pg_isready".into(), "-q".into()]).words(),
        "exec pg_isready -q"
    );
    assert_eq!(ReadyProbe::Log("up".into()).words(), "log \"up\"");
}

#[test]
fn the_bound_is_milliseconds_or_seconds_within_an_hour() {
    assert_eq!(parse_ready_within("90000"), Ok(90_000));
    assert_eq!(parse_ready_within("90s"), Ok(90_000));
    assert_eq!(parse_ready_within(" 250ms "), Ok(250));
    assert_eq!(parse_ready_within("3600s"), Ok(3_600_000));
    for wrong in ["", "0", "0s", "3601s", "-5", "1m", "soon"] {
        assert!(parse_ready_within(wrong).is_err(), "{wrong:?} was read");
    }
}
