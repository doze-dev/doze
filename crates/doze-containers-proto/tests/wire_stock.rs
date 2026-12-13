//! What one owner for the stock added to the control protocol, all additive (the number stays 1): `stock` on
//! `events` and the stock's events, an image's `used_by`, a container's `owner`, the engine view's `seq`, and a
//! `stats` sample's `footprint_bytes`. A line an older peer writes still reads and writes back the same bytes, and a
//! newer event an older client does not know reads as `unknown`.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::control::{
    DiskReclaimView, DiskView, EngineView, Event, EventKind, ImageGone, ImageView, Op, Owner,
    Request, StatsView, VolumeView,
};
use doze_containers_proto::labels;
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

fn same<T: serde::Serialize + serde::de::DeserializeOwned>(old: &str) -> T {
    let value: T = decode(old.as_bytes()).unwrap();
    assert_eq!(line(&value), old);
    value
}

fn digest() -> String {
    format!("sha256:{}", "cd".repeat(32))
}

#[test]
fn events_without_stock_writes_what_it_wrote_and_stock_is_asked_by_name() {
    let old: Request = same(r#"{"id":1,"op":"events","since":7}"#);
    assert_eq!(
        old.op,
        Op::Events {
            since: Some(7),
            stock: false
        }
    );
    let asked = Request {
        id: 2,
        op: Op::Events {
            since: None,
            stock: true,
        },
    };
    assert_eq!(line(&asked), r#"{"id":2,"op":"events","stock":true}"#);
}

#[test]
fn each_stock_event_round_trips_and_says_it_is_stock() {
    let image: ImageView = same(&format!(
        r#"{{"digest":"{}","references":["redis:8"],"platform":{{"os":"linux","architecture":"arm64"}},"unique_bytes":5,"shared_bytes":0,"pulled_ms":1}}"#,
        digest()
    ));
    assert_eq!(image.used_by, None, "an older engine does not say");
    let used = ImageView {
        used_by: Some(vec!["abc".into()]),
        ..image.clone()
    };
    assert!(line(&used).ends_with(r#""used_by":["abc"]}"#));
    let volume = VolumeView {
        name: "data".into(),
        bytes: 3,
        used_by: Vec::new(),
        anonymous: false,
        labels: [(labels::STACK.to_owned(), "shop".to_owned())].into(),
    };
    let reclaimable = DiskReclaimView {
        dry_run: true,
        images: vec![ImageGone {
            digest: image.digest.clone(),
            references: vec!["redis:8".into()],
            bytes: 5,
        }],
        volumes: Vec::new(),
        bytes: 5,
    };
    let kinds = [
        (EventKind::Image(used), "image"),
        (
            EventKind::ImageRemoved {
                digest: image.digest.clone(),
            },
            "image-removed",
        ),
        (EventKind::Volume(volume), "volume"),
        (
            EventKind::VolumeRemoved {
                name: "data".into(),
            },
            "volume-removed",
        ),
        (
            EventKind::Disk {
                disk: DiskView::default(),
                reclaimable,
            },
            "disk",
        ),
    ];
    for (kind, name) in kinds {
        assert!(kind.is_stock(), "{name}");
        let event = Event {
            seq: 9,
            at_ms: 10,
            kind,
        };
        let written = line(&event);
        assert!(
            written.starts_with(&format!(r#"{{"seq":9,"at_ms":10,"event":"{name}""#)),
            "{written}"
        );
        assert_eq!(decode::<Event>(written.as_bytes()).unwrap(), event);
    }
    assert!(!EventKind::ContainerRemoved { id: "a".into() }.is_stock());
}

/// An engine newer than the client sends an event the client has never heard of: it reads, as `unknown`, and the
/// stream goes on (before, the line failed to parse and the stream ended).
#[test]
fn an_event_the_client_does_not_know_reads_as_unknown() {
    let event: Event =
        decode(br#"{"seq":3,"at_ms":4,"event":"something-new","whatever":{"a":1}}"#).unwrap();
    assert_eq!(event.kind, EventKind::Unknown);
    assert_eq!(event.seq, 3);
}

#[test]
fn a_container_says_its_owner_and_an_older_line_reads_as_no_one() {
    let old = r#"{"id":"a","name":"web","image":"nginx","image_digest":"DIGEST","phase":"running","stack":"blog","created_ms":1,"request":{},"sleep":{"rule":"default"}}"#
        .replace("DIGEST", &digest());
    let read: doze_containers_proto::control::ContainerView = decode(old.as_bytes()).unwrap();
    assert_eq!(read.owner, Owner::None);
    let owned = doze_containers_proto::control::ContainerView {
        owner: Owner::Compose {
            project: "blog".into(),
            service: Some("web".into()),
        },
        ..read
    };
    let written = line(&owned);
    assert!(
        written.contains(r#""owner":{"kind":"compose","project":"blog","service":"web"}"#),
        "{written}"
    );
    assert_eq!(
        decode::<doze_containers_proto::control::ContainerView>(written.as_bytes()).unwrap(),
        owned
    );
}

#[test]
fn seq_and_footprint_are_absent_when_unknown() {
    let engine: EngineView =
        same(r#"{"vm":"awake","footprint_bytes":0,"running":0,"version":"1","seq":12}"#);
    assert_eq!(engine.seq, Some(12));
    let sample: StatsView = same(r#"{"containers":[],"footprint_bytes":900}"#);
    assert_eq!(sample.footprint_bytes, Some(900));
    let older: StatsView = same(r#"{"containers":[]}"#);
    assert_eq!(older.footprint_bytes, None);
}
