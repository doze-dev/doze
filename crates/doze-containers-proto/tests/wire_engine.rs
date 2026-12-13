//! The control protocol's additions for Doze (integration plan W1, W2) as bytes: the hello in the stack daemon's
//! shape, `engine.stop {force, exit}`, `stats` and its event, `disk.reclaim` and its answer, and the new fields of
//! the container and engine views. Each line read in its older form still reads.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::StreamTicket;
use doze_containers_proto::control::{
    Answer, ContainerStatsView, DiskReclaimView, EngineView, Event, EventKind, Frame, FrameBody,
    Greeting, Hello, ImageGone, Op, Request, StatsView, VmPhase, VolumeGone,
};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn the_hello_has_the_stack_daemons_shape() {
    assert_eq!(
        line(&Greeting::client("cli", "1.0.0")),
        r#"{"hello":{"proto":1,"client":"cli","version":"1.0.0"}}"#
    );
    assert_eq!(
        line(&Greeting::stream("app", "", StreamTicket("t-9".into()))),
        r#"{"hello":{"proto":1,"client":"app","stream":"t-9"}}"#
    );
    // The engine's own: no client name, as the stack daemon's.
    let engine = Greeting {
        hello: Hello {
            proto: 1,
            version: "0.0.0".into(),
            ..Hello::default()
        },
    };
    assert_eq!(line(&engine), r#"{"hello":{"proto":1,"version":"0.0.0"}}"#);
    // A hello from a newer client with fields this one does not know still reads.
    let newer: Greeting =
        decode(br#"{"hello":{"proto":1,"client":"cli","features":["x"]}}"#).unwrap();
    assert_eq!(newer.hello.client, "cli");
    // The bare form of before is not a control hello.
    assert!(decode::<Greeting>(br#"{"proto":1,"peer":"cli"}"#).is_err());
}

#[test]
fn engine_stop_carries_force_and_exit_and_the_bare_form_reads_as_neither() {
    let bare: Request = decode(br#"{"id":1,"op":"engine.stop"}"#).unwrap();
    assert_eq!(
        bare.op,
        Op::EngineStop {
            force: false,
            exit: false
        }
    );
    assert_eq!(line(&bare), r#"{"id":1,"op":"engine.stop"}"#);
    let both = Request {
        id: 2,
        op: Op::EngineStop {
            force: true,
            exit: true,
        },
    };
    assert_eq!(
        line(&both),
        r#"{"id":2,"op":"engine.stop","force":true,"exit":true}"#
    );
}

#[test]
fn stats_is_a_stream_of_samples() {
    assert_eq!(
        line(&Request {
            id: 3,
            op: Op::Stats { interval_ms: None }
        }),
        r#"{"id":3,"op":"stats"}"#
    );
    assert_eq!(
        line(&Request {
            id: 4,
            op: Op::Stats {
                interval_ms: Some(500)
            }
        }),
        r#"{"id":4,"op":"stats","interval_ms":500}"#
    );
    let sample = Frame {
        id: 4,
        body: FrameBody::Event(Event {
            seq: 1,
            at_ms: 1_700_000_000_000,
            kind: EventKind::Stats(StatsView {
                containers: vec![
                    ContainerStatsView {
                        id: "abc".into(),
                        memory_bytes: 7_340_032,
                        cpu_usec: 120_000,
                        cpu_percent: None,
                        pids: 3,
                        net_rx_bytes: None,
                        net_tx_bytes: None,
                    },
                    ContainerStatsView {
                        id: "def".into(),
                        memory_bytes: 1024,
                        cpu_usec: 5,
                        cpu_percent: Some(12.5),
                        pids: 1,
                        net_rx_bytes: None,
                        net_tx_bytes: None,
                    },
                ],
                footprint_bytes: None,
            }),
        }),
    };
    let text = r#"{"id":4,"event":{"seq":1,"at_ms":1700000000000,"event":"stats","containers":[{"id":"abc","memory_bytes":7340032,"cpu_usec":120000,"pids":3},{"id":"def","memory_bytes":1024,"cpu_usec":5,"cpu_percent":12.5,"pids":1}]}}"#;
    assert_eq!(line(&sample), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), sample);
}

#[test]
fn disk_reclaim_answers_exactly_what_goes() {
    let bare: Request = decode(br#"{"id":5,"op":"disk.reclaim"}"#).unwrap();
    assert_eq!(
        bare.op,
        Op::DiskReclaim {
            dry_run: false,
            volumes: false
        }
    );
    assert_eq!(
        line(&Request {
            id: 6,
            op: Op::DiskReclaim {
                dry_run: true,
                volumes: true
            }
        }),
        r#"{"id":6,"op":"disk.reclaim","dry_run":true,"volumes":true}"#
    );
    let digest = format!("sha256:{}", "ab".repeat(32));
    let answer = Frame {
        id: 6,
        body: FrameBody::Ok(Answer::Reclaimed(DiskReclaimView {
            dry_run: true,
            images: vec![ImageGone {
                digest: digest.parse().unwrap(),
                references: vec!["docker.io/library/alpine:3".into()],
                bytes: 4096,
            }],
            volumes: vec![VolumeGone {
                name: "pgdata".into(),
                bytes: 100,
                last_used_ms: None,
            }],
            bytes: 4196,
        })),
    };
    let text = format!(
        r#"{{"id":6,"ok":{{"reclaimed":{{"dry_run":true,"images":[{{"digest":"{digest}","references":["docker.io/library/alpine:3"],"bytes":4096}}],"volumes":[{{"name":"pgdata","bytes":100}}],"bytes":4196}}}}}}"#
    );
    assert_eq!(line(&answer), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), answer);
    // Nothing to give back, done for real: the empty lists that say nothing are left out but `images`.
    assert_eq!(
        line(&Answer::Reclaimed(DiskReclaimView::default())),
        r#"{"reclaimed":{"images":[],"bytes":0}}"#
    );
}

#[test]
fn the_views_new_fields_are_absent_when_unknown_and_read_back() {
    let engine = EngineView {
        vm: VmPhase::Asleep,
        step: None,
        problem: None,
        footprint_bytes: 0,
        running: 0,
        sleeps_at_ms: None,
        version: "0.0.0".into(),
        wakes_in_ms: None,
        warm_bytes: None,
        last_reclaim: None,
        since_ms: None,
        last_wake: None,
        needs_you: Vec::new(),
        daemon_bytes: None,
        connect_wakes_in_ms: None,
        warm_secs: None,
        slept_because: None,
        seq: None,
    };
    let before = r#"{"vm":"asleep","footprint_bytes":0,"running":0,"version":"0.0.0"}"#;
    assert_eq!(line(&engine), before);
    assert_eq!(decode::<EngineView>(before.as_bytes()).unwrap(), engine);
    let since = EngineView {
        since_ms: Some(42),
        ..engine
    };
    assert!(line(&since).ends_with(r#""since_ms":42}"#));
    // A container as an engine before these fields wrote it reads with none of them.
    let digest = format!("sha256:{}", "cd".repeat(32));
    let old = format!(
        r#"{{"id":"a","name":"web","image":"nginx","image_digest":"{digest}","phase":"asleep","created_ms":1,"request":{{}},"sleep":{{"rule":"after","idle_secs":60}}}}"#
    );
    let view: doze_containers_proto::control::ContainerView = decode(old.as_bytes()).unwrap();
    assert_eq!(
        (view.slept_at_ms, view.last_memory_bytes, view.wakes),
        (None, None, 0)
    );
    let counted = doze_containers_proto::control::ContainerView {
        slept_at_ms: Some(1_700_000_000_000),
        last_memory_bytes: Some(74_448_896),
        wakes: 3,
        ..view
    };
    assert!(
        line(&counted)
            .ends_with(r#""slept_at_ms":1700000000000,"last_memory_bytes":74448896,"wakes":3}"#),
        "{}",
        line(&counted)
    );
}
