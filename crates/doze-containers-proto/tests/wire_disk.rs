//! Volumes, named and anonymous, and the `disk` event of the guest protocol, as they read on the wire.
#![allow(clippy::unwrap_used)] // WHY: a test of fixed lines

use doze_containers_proto::guest;
use doze_containers_proto::guest::{Answer, Event, Frame, Op, Request, VolumeListing};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

const NAME: &str = "e9b865135ec94c74f56d2d90765b300bfb561a9756d7e1bcfc690c07a72d728f";

#[test]
fn anonymous_volumes_on_the_wire() {
    let create = Request {
        id: 30,
        op: Op::VolumeCreate {
            name: NAME.into(),
            uid: 0,
            gid: 0,
            mode: 0o755,
            anonymous: true,
        },
    };
    assert_eq!(
        line(&create),
        format!(
            r#"{{"id":30,"op":"volume-create","name":"{NAME}","uid":0,"gid":0,"mode":493,"anonymous":true}}"#
        )
    );
    assert_eq!(decode::<Request>(line(&create).as_bytes()).unwrap(), create);
    // A volume with a name is written as it always was, and a line from before the field is one with a name.
    let named = Request {
        id: 9,
        op: Op::VolumeCreate {
            name: "pgdata".into(),
            uid: 999,
            gid: 999,
            mode: 0o700,
            anonymous: false,
        },
    };
    let before = r#"{"id":9,"op":"volume-create","name":"pgdata","uid":999,"gid":999,"mode":448}"#;
    assert_eq!(line(&named), before);
    assert_eq!(decode::<Request>(before.as_bytes()).unwrap(), named);

    let listed = Frame::Ok {
        id: 31,
        answer: Answer::Volumes {
            volumes: vec![
                VolumeListing {
                    name: NAME.into(),
                    used_by: vec!["db".into()],
                    bytes: None,
                    complete: true,
                    anonymous: true,
                },
                VolumeListing {
                    name: "pgdata".into(),
                    used_by: Vec::new(),
                    bytes: None,
                    complete: true,
                    anonymous: false,
                },
            ],
            disk_bytes: 67_371_577_344,
            disk_free_bytes: 59_000_000_000,
        },
    };
    assert_eq!(
        line(&listed),
        format!(
            r#"{{"ok":{{"id":31,"answer":{{"volumes":{{"volumes":[{{"name":"{NAME}","used_by":["db"],"anonymous":true}},{{"name":"pgdata","used_by":[]}}],"disk_bytes":67371577344,"disk_free_bytes":59000000000}}}}}}}}"#
        )
    );
    assert_eq!(decode::<Frame>(line(&listed).as_bytes()).unwrap(), listed);
}

#[test]
fn a_release_can_take_the_containers_anonymous_volumes_with_it() {
    let with = Request {
        id: 32,
        op: Op::Release {
            container: "db".into(),
            volumes: vec![NAME.into()],
        },
    };
    assert_eq!(
        line(&with),
        format!(r#"{{"id":32,"op":"release","container":"db","volumes":["{NAME}"]}}"#)
    );
    assert_eq!(decode::<Request>(line(&with).as_bytes()).unwrap(), with);
    // Without the field a release is the line it always was, and removes no volume.
    let plain = Request {
        id: 33,
        op: Op::Release {
            container: "db".into(),
            volumes: Vec::new(),
        },
    };
    let before = r#"{"id":33,"op":"release","container":"db"}"#;
    assert_eq!(line(&plain), before);
    assert_eq!(decode::<Request>(before.as_bytes()).unwrap(), plain);
}

#[test]
fn the_disk_event_on_the_wire() {
    let full = Frame::Event(Event::Disk {
        full: true,
        disk_bytes: 67_371_577_344,
        disk_free_bytes: 1_048_576,
    });
    assert_eq!(
        line(&full),
        r#"{"event":{"event":"disk","full":true,"disk_bytes":67371577344,"disk_free_bytes":1048576}}"#
    );
    assert_eq!(decode::<Frame>(line(&full).as_bytes()).unwrap(), full);
    let room = Frame::Event(Event::Disk {
        full: false,
        disk_bytes: 67_371_577_344,
        disk_free_bytes: 268_435_456,
    });
    assert_eq!(
        line(&room),
        r#"{"event":{"event":"disk","full":false,"disk_bytes":67371577344,"disk_free_bytes":268435456}}"#
    );
    assert_eq!(decode::<Frame>(line(&room).as_bytes()).unwrap(), room);
}

#[test]
fn the_engine_may_ask_for_the_disk_to_be_trimmed() {
    let trim = Request {
        id: 33,
        op: Op::Trim,
    };
    assert_eq!(line(&trim), r#"{"id":33,"op":"trim"}"#);
    let trimmed = Frame::Ok {
        id: 33,
        answer: Answer::Trimmed {
            bytes: 1_073_741_824,
        },
    };
    assert_eq!(
        line(&trimmed),
        r#"{"ok":{"id":33,"answer":{"trimmed":{"bytes":1073741824}}}}"#
    );
    assert_eq!(decode::<Frame>(line(&trimmed).as_bytes()).unwrap(), trimmed);
}

#[test]
#[allow(clippy::too_many_lines)] // WHY: the golden lines of one family of requests, together
fn volumes_on_the_wire() {
    let create = guest::Request {
        id: 9,
        op: guest::Op::VolumeCreate {
            name: "pgdata".into(),
            uid: 999,
            gid: 999,
            mode: 0o700,
            anonymous: false,
        },
    };
    assert_eq!(
        line(&create),
        r#"{"id":9,"op":"volume-create","name":"pgdata","uid":999,"gid":999,"mode":448}"#
    );
    // Left out, the owner is root and the mode Docker's 0755.
    let plain: guest::Request = decode(br#"{"id":9,"op":"volume-create","name":"v"}"#).unwrap();
    assert_eq!(
        plain.op,
        guest::Op::VolumeCreate {
            name: "v".into(),
            uid: 0,
            gid: 0,
            mode: 0o755,
            anonymous: false,
        }
    );
    let remove = guest::Request {
        id: 10,
        op: guest::Op::VolumeRemove {
            name: "pgdata".into(),
        },
    };
    assert_eq!(
        line(&remove),
        r#"{"id":10,"op":"volume-remove","name":"pgdata"}"#
    );
    let prune = guest::Request {
        id: 11,
        op: guest::Op::VolumePrune {
            names: vec!["a".into(), "b".into()],
        },
    };
    assert_eq!(
        line(&prune),
        r#"{"id":11,"op":"volume-prune","names":["a","b"]}"#
    );
    let list = guest::Request {
        id: 12,
        op: guest::Op::VolumeList { sizes: true },
    };
    assert_eq!(line(&list), r#"{"id":12,"op":"volume-list","sizes":true}"#);
    let volumes = guest::Frame::Ok {
        id: 12,
        answer: guest::Answer::Volumes {
            volumes: vec![
                guest::VolumeListing {
                    name: "pgdata".into(),
                    used_by: vec!["db".into()],
                    bytes: Some(41_234_432),
                    complete: true,
                    anonymous: false,
                },
                guest::VolumeListing {
                    name: "huge".into(),
                    used_by: vec![],
                    bytes: Some(8_192_000_000),
                    complete: false,
                    anonymous: false,
                },
            ],
            disk_bytes: 67_371_577_344,
            disk_free_bytes: 59_000_000_000,
        },
    };
    assert_eq!(
        line(&volumes),
        r#"{"ok":{"id":12,"answer":{"volumes":{"volumes":[{"name":"pgdata","used_by":["db"],"bytes":41234432},{"name":"huge","used_by":[],"bytes":8192000000,"complete":false}],"disk_bytes":67371577344,"disk_free_bytes":59000000000}}}}"#
    );
    assert_eq!(
        decode::<guest::Frame>(line(&volumes).as_bytes()).unwrap(),
        volumes
    );
    let pruned = guest::Frame::Ok {
        id: 11,
        answer: guest::Answer::Pruned(vec!["a".into()]),
    };
    assert_eq!(
        line(&pruned),
        r#"{"ok":{"id":11,"answer":{"pruned":["a"]}}}"#
    );
}
