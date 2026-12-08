//! What track C0 added to the control protocol for the CLI, the terminal UI and the app (all additive; the protocol
//! number stays 1): the container phase `dozing`, the engine's kept `last_wake`, a running container's
//! `memory_bytes`, a volume's `last_used_ms`. Each line an older engine writes still reads, and a view without the
//! new fields writes the bytes it wrote before.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::control::{
    ContainerPhase, ContainerView, DiskReclaimView, EngineView, Event, EventKind, NeedsYouView,
    VolumeGone, WakeView,
};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

const OLD_ENGINE: &str = r#"{"vm":"awake","footprint_bytes":7,"running":1,"version":"0.1.0"}"#;

fn old_container() -> String {
    let digest = format!("sha256:{}", "cd".repeat(32));
    format!(
        r#"{{"id":"a","name":"web","image":"nginx","image_digest":"{digest}","phase":"running","created_ms":1,"request":{{}},"sleep":{{"rule":"default"}}}}"#
    )
}

#[test]
fn an_older_engines_lines_read_with_none_of_the_new_fields_and_write_back_the_same() {
    let engine: EngineView = decode(OLD_ENGINE.as_bytes()).unwrap();
    assert_eq!(
        (
            engine.last_wake.clone(),
            engine.daemon_bytes,
            engine.connect_wakes_in_ms
        ),
        (None, None, None)
    );
    assert_eq!(line(&engine), OLD_ENGINE);
    let old = old_container();
    let container: ContainerView = decode(old.as_bytes()).unwrap();
    assert_eq!(container.memory_bytes, None);
    // Written back, the new field is not there (the request is written out in full, as before).
    assert!(!line(&container).contains("memory_bytes"));
    assert!(line(&container).ends_with(r#""sleep":{"rule":"default"}}"#));
    assert_eq!(
        decode::<ContainerView>(line(&container).as_bytes()).unwrap(),
        container
    );
    let reclaim: DiskReclaimView =
        decode(br#"{"images":[],"volumes":[{"name":"pgdata","bytes":100}],"bytes":100}"#).unwrap();
    assert_eq!(reclaim.volumes[0].last_used_ms, None);
    assert_eq!(
        line(&reclaim),
        r#"{"images":[],"volumes":[{"name":"pgdata","bytes":100}],"bytes":100}"#
    );
}

#[test]
fn the_last_wake_is_kept_on_the_engine_view() {
    let new = r#"{"vm":"awake","footprint_bytes":7,"running":1,"version":"0.1.0","last_wake":{"cause":"docker: POST /containers/create","took_ms":431,"stages":[["boot",210],["agent",120],["mounts",101]],"at_ms":1796374800000}}"#;
    let engine: EngineView = decode(new.as_bytes()).unwrap();
    assert_eq!(
        engine.last_wake,
        Some(WakeView {
            cause: "docker: POST /containers/create".into(),
            took_ms: 431,
            stages: vec![
                ("boot".into(), 210),
                ("agent".into(), 120),
                ("mounts".into(), 101)
            ],
            at_ms: 1_796_374_800_000,
            client: None,
        })
    );
    assert_eq!(line(&engine), new);
    // No stages measured: the list is left out.
    let bare: WakeView =
        decode(br#"{"cause":"control: engine.wake","took_ms":9,"at_ms":1}"#).unwrap();
    assert!(bare.stages.is_empty());
    assert_eq!(
        line(&bare),
        r#"{"cause":"control: engine.wake","took_ms":9,"at_ms":1}"#
    );
}

#[test]
fn a_container_keeps_its_last_wake_and_the_wake_event_names_it() {
    let old = old_container();
    let new = old.replace(
        r#""sleep":{"rule":"default"}}"#,
        r#""sleep":{"rule":"default"},"last_wake":{"cause":"published port 5432","took_ms":702,"at_ms":7}}"#,
    );
    let view: ContainerView = decode(new.as_bytes()).unwrap();
    assert_eq!(
        view.last_wake,
        Some(WakeView {
            cause: "published port 5432".into(),
            took_ms: 702,
            stages: Vec::new(),
            at_ms: 7,
            client: None,
        })
    );
    assert!(
        line(&view)
            .ends_with(r#""last_wake":{"cause":"published port 5432","took_ms":702,"at_ms":7}}"#)
    );
    assert_eq!(
        decode::<ContainerView>(old.as_bytes()).unwrap().last_wake,
        None
    );
    // The event: a VM wake as an older engine writes it reads with no container and writes back the same.
    let vm = r#"{"seq":1,"at_ms":2,"event":"wake","cause":"control: engine.wake","took_ms":431}"#;
    let event: Event = decode(vm.as_bytes()).unwrap();
    assert!(matches!(
        &event.kind,
        EventKind::Wake {
            container: None,
            ..
        }
    ));
    assert_eq!(line(&event), vm);
    let woken =
        r#"{"seq":2,"at_ms":3,"event":"wake","cause":"exec","took_ms":80,"container":"pg"}"#;
    let event: Event = decode(woken.as_bytes()).unwrap();
    assert!(matches!(&event.kind, EventKind::Wake { container: Some(c), .. } if c == "pg"));
    assert_eq!(line(&event), woken);
}

#[test]
fn a_frozen_container_is_dozing_and_a_running_one_carries_its_memory() {
    assert_eq!(line(&ContainerPhase::Dozing), r#""dozing""#);
    assert_eq!(
        decode::<ContainerPhase>(br#""dozing""#).unwrap(),
        ContainerPhase::Dozing
    );
    // The phases of before keep their words.
    for (phase, word) in [
        (ContainerPhase::Created, "created"),
        (ContainerPhase::Running, "running"),
        (ContainerPhase::Asleep, "asleep"),
        (ContainerPhase::Waking, "waking"),
        (ContainerPhase::Exited, "exited"),
    ] {
        assert_eq!(line(&phase), format!("\"{word}\""));
    }
    let old = old_container();
    let new = old
        .replace(r#""phase":"running""#, r#""phase":"dozing""#)
        .replace(
            r#""sleep":{"rule":"default"}}"#,
            r#""sleep":{"rule":"default"},"memory_bytes":64000000}"#,
        );
    let view: ContainerView = decode(new.as_bytes()).unwrap();
    assert_eq!(view.phase, ContainerPhase::Dozing);
    assert_eq!(view.memory_bytes, Some(64_000_000));
    assert!(line(&view).contains(r#""phase":"dozing""#));
    assert!(line(&view).ends_with(r#""sleep":{"rule":"default"},"memory_bytes":64000000}"#));
    assert_eq!(
        decode::<ContainerView>(line(&view).as_bytes()).unwrap(),
        view
    );
}

#[test]
fn an_engine_says_what_it_costs_asleep_and_how_long_a_connection_waits() {
    let new = r#"{"vm":"asleep","footprint_bytes":0,"running":0,"version":"0.1.0","daemon_bytes":8283750,"connect_wakes_in_ms":702}"#;
    let engine: EngineView = decode(new.as_bytes()).unwrap();
    assert_eq!(
        (engine.daemon_bytes, engine.connect_wakes_in_ms),
        (Some(8_283_750), Some(702))
    );
    assert_eq!(line(&engine), new);
}

#[test]
fn a_volume_that_goes_says_when_it_was_last_used() {
    let gone = VolumeGone {
        name: "old_pgdata".into(),
        bytes: 5,
        last_used_ms: Some(1_794_000_000_000),
    };
    let text = r#"{"name":"old_pgdata","bytes":5,"last_used_ms":1794000000000}"#;
    assert_eq!(line(&gone), text);
    assert_eq!(decode::<VolumeGone>(text.as_bytes()).unwrap(), gone);
}

#[test]
fn a_notice_carries_its_kind_and_subject_and_an_older_line_still_reads() {
    // As an engine before the notice had a kind wrote it: the fault's fields alone.
    let old = r#"{"seq":1,"at_ms":2,"event":"needs-you","code":"host","message":"port 7700 is taken","hint":"free it"}"#;
    let event: Event = decode(old.as_bytes()).unwrap();
    let EventKind::NeedsYou(n) = &event.kind else {
        panic!("not a notice: {event:?}");
    };
    assert_eq!(
        (n.fault.message.as_str(), n.fault.hint.as_deref()),
        ("port 7700 is taken", Some("free it"))
    );
    assert_eq!(
        (n.kind.as_str(), n.subject.as_str(), n.cleared, n.since_ms),
        ("", "", false, 0)
    );
    assert!(n.details.is_empty());
    let new = r#"{"seq":3,"at_ms":4,"event":"needs-you","code":"host","message":"search did not start: port 7700 is taken by pid 812 (meilisearch)","kind":"port-taken","subject":"abc","since_ms":4,"details":{"holder_pid":"812","port":"7700"}}"#;
    let event: Event = decode(new.as_bytes()).unwrap();
    let EventKind::NeedsYou(n) = &event.kind else {
        panic!("not a notice: {event:?}");
    };
    assert_eq!((n.kind.as_str(), n.subject.as_str()), ("port-taken", "abc"));
    assert_eq!(n.details.get("holder_pid").map(String::as_str), Some("812"));
    assert_eq!(line(&event), new);
    let cleared: NeedsYouView = decode(
        br#"{"code":"host","message":"x","kind":"port-taken","subject":"abc","cleared":true,"since_ms":4}"#,
    )
    .unwrap();
    assert!(cleared.cleared);
    // What stands now rides on the engine view; none is left out.
    let engine: EngineView = decode(
        br#"{"vm":"failed","footprint_bytes":0,"running":0,"version":"0.1.0","needs_you":[{"code":"wake-failed","message":"The containers engine could not wake, at boot: no APFS","kind":"wake-failed","since_ms":9}]}"#,
    )
    .unwrap();
    assert_eq!(engine.needs_you.len(), 1);
    assert_eq!(engine.needs_you[0].kind, "wake-failed");
    let none: EngineView = decode(OLD_ENGINE.as_bytes()).unwrap();
    assert!(none.needs_you.is_empty());
}

/// The engine's own lines. The first is copied from its tests (doze-containers `src/tests/ports.rs`): a wake of
/// the VM, its stages named by what was done. The second is a container's wake in the shape doze-containers #15
/// sends and its `tests/whole.rs` asserts field by field (`engine`, the VM's stages, `container`, the start's;
/// `took_ms` the whole wait); that test builds no literal line, so this one is written from it.
#[test]
fn the_engines_wake_lines_read_and_write_back_the_same() {
    let vm = r#"{"seq":7,"at_ms":1000,"event":"wake","cause":"docker: POST /containers/create","took_ms":612,"stages":[["kernel booted, agent ready",258]]}"#;
    let event: Event = decode(vm.as_bytes()).unwrap();
    let EventKind::Wake {
        stages, container, ..
    } = &event.kind
    else {
        panic!("not a wake: {event:?}");
    };
    assert_eq!(stages, &[("kernel booted, agent ready".to_owned(), 258)]);
    assert_eq!(container, &None);
    assert_eq!(line(&event), vm);
    let whole = r#"{"seq":9,"at_ms":2000,"event":"wake","cause":"published port 5432","took_ms":702,"stages":[["engine",431],["helper started, sockets bound",431],["kernel booted, agent ready",0],["clock set, agent's list reconciled",0],["container",271],["process started",271]],"container":"1a2b3c4d5e6f"}"#;
    let event: Event = decode(whole.as_bytes()).unwrap();
    let EventKind::Wake {
        took_ms,
        stages,
        container,
        ..
    } = &event.kind
    else {
        panic!("not a wake: {event:?}");
    };
    assert_eq!(*took_ms, 702);
    let part = |name: &str| stages.iter().find(|(n, _)| n == name).map(|(_, ms)| *ms);
    assert_eq!((part("engine"), part("container")), (Some(431), Some(271)));
    assert_eq!(container.as_deref(), Some("1a2b3c4d5e6f"));
    assert_eq!(line(&event), whole);
}
