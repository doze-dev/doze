//! A container that went without the daemon, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::engine::{Prepared, ensure};
use super::super::kept_tests::{Stack, container, data, id, mount, unnamed};
use super::super::request::{BLOCK_LABEL, STACK_LABEL};
use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};

const DATA: &str = "/var/lib/postgresql";

fn on(op: &str, ok: Value) -> Value {
    json!({"on": op, "frames": [{"ok": ok}]})
}

fn volumes(all: &[Value]) -> Value {
    json!({"on": "volume.list", "repeat": true, "frames": [{"ok": {"volumes": all}}]})
}

fn not_there() -> Value {
    json!({"on": "container.inspect", "frames": [{"err": {"code": "not-found", "message": "no"}}]})
}

fn makes(id: &str) -> Value {
    on(
        "container.create",
        json!({"container": container(id, json!({}))}),
    )
}

fn there(id: &str, request: Value) -> Value {
    on(
        "container.inspect",
        json!({"container": container(id, request)}),
    )
}

/// An unnamed volume that no container mounts.
fn loose(name: &str) -> Value {
    let mut v = unnamed(name, "x");
    v["used_by"] = json!([]);
    v
}

/// The same, with the word of an engine that says what it made it for.
fn labelled(name: &str, block: &str, path: &str) -> Value {
    let mut v = loose(name);
    v["labels"] =
        json!({STACK_LABEL: "shop", BLOCK_LABEL: block, doze_containers_proto::labels::PATH: path});
    v
}

fn start(s: &Stack, script: &[Value]) -> (Result<Prepared, String>, FakeEngine) {
    let (want, first) = s.want("");
    let fake = s.engine(script);
    let made = ensure(
        fake.socket(),
        &want,
        &first,
        &Default::default(),
        &Default::default(),
    );
    (made, fake)
}

/// The volumes the new container is asked for.
fn mounted(fake: &FakeEngine) -> Vec<String> {
    let seen = fake.seen();
    let line = seen.iter().find(|l| l.contains("container.create"));
    let v: Value = serde_json::from_str(line.unwrap()).unwrap();
    let mounts: Vec<Mount> = serde_json::from_value(v["request"]["mounts"].clone()).unwrap();
    named(&mounts).map(str::to_owned).collect()
}

/// `docker rm`, `doze containers rm` and the app remove a container and leave its volumes. The daemon is not there to see it.
#[test]
fn a_container_removed_by_hand_is_made_again_on_its_unnamed_volume() {
    let s = Stack::new("byhand");
    let (want, _) = s.want("");
    // Any start that finds it notes it: also one that an older doze made.
    let mut request = json!({"mounts": [mount(&data(), DATA)]});
    request["labels"]["dev.doze.spec"] = want.fingerprint().into();
    let (made, _) = start(&s, &[there(&id("01d0"), request)]);
    made.unwrap();
    let (made, fake) = start(
        &s,
        &[not_there(), volumes(&[loose(&data())]), makes(&id("5ea7"))],
    );
    made.unwrap();
    assert_eq!(mounted(&fake), [data()]);
}

/// The daemon that made it is killed before anybody looks at it again.
#[test]
fn it_is_noted_as_soon_as_it_is_made() {
    let s = Stack::new("asmade");
    let made_with = json!({"mounts": [mount(&data(), DATA)]});
    let create = on(
        "container.create",
        json!({"container": container(&id("01d0"), made_with)}),
    );
    let (made, _) = start(&s, &[not_there(), volumes(&[]), create]);
    made.unwrap();
    assert_eq!(names(s.want("").1.folder(), "shop-db"), [data()]);
}

/// Of an engine that labels them, and a home that has no note.
#[test]
fn a_volume_that_says_it_is_the_blocks_is_taken_over_and_of_several_none() {
    let s = Stack::new("says");
    let others = [
        labelled(&id("0a"), "cache", DATA),
        loose(&id("0b")),
        labelled(&id("0c"), "db", "/other"),
    ];
    let one = [&others[..], &[labelled(&data(), "db", DATA)]].concat();
    let (made, fake) = start(&s, &[not_there(), volumes(&one), makes(&id("5ea7"))]);
    made.unwrap();
    let mut has = mounted(&fake);
    has.sort();
    assert_eq!(has, [id("0c"), data()]);

    let s = Stack::new("several");
    let two = [
        labelled(&id("0d"), "db", DATA),
        labelled(&data(), "db", DATA),
    ];
    let (made, fake) = start(&s, &[not_there(), volumes(&two)]);
    let why = made.unwrap_err();
    assert!(
        why.contains(&id("0d")) && why.contains(&data()) && why.contains(DATA),
        "{why}"
    );
    assert!(!fake.ops().iter().any(|o| o == "container.create"));
}

/// Its volume went with it: an empty one in its place is a person's to ask for.
#[test]
fn nothing_starts_empty_where_an_unnamed_volume_held_data() {
    let s = Stack::new("went");
    let (want, first) = s.want("");
    let last = Last {
        id: id("01d0"),
        ran: true,
        mounts: vec![mount(&data(), DATA)],
        ..Last::default()
    };
    put(first.folder(), &want, &last);
    let (made, fake) = start(&s, &[not_there(), volumes(&[])]);
    let why = made.unwrap_err();
    assert!(
        why.contains(&data()) && why.contains("doze reset db"),
        "{why}"
    );
    assert!(!fake.ops().iter().any(|o| o == "container.create"));
    drop(fake);
    // One that never ran held nothing.
    put(first.folder(), &want, &Last { ran: false, ..last });
    let (made, _) = start(&s, &[not_there(), volumes(&[]), makes(&id("5ea7"))]);
    made.unwrap();
}

/// Whether its image keeps something is known once it was made.
#[test]
fn a_container_without_a_volume_is_known_by_the_last_one() {
    let s = Stack::new("without");
    let (want, first) = s.want("");
    let none = |body: &str| super::super::without_volume(&s.cfg(body));
    assert!(none("").is_empty(), "it was not made yet");
    let last = Last {
        id: id("01d0"),
        ran: true,
        ..Last::default()
    };
    put(first.folder(), &want, &last);
    assert_eq!(none(""), ["db"]);
    assert!(none("  volume \"data\" { path = \"/data\" }\n").is_empty());
    let mounts = vec![mount(&data(), DATA)];
    put(first.folder(), &want, &Last { mounts, ..last });
    assert!(none("").is_empty(), "its image has one");
}

/// Missing is "nothing", damaged is not.
#[test]
fn a_note_that_does_not_read_starts_nothing() {
    let s = Stack::new("damaged");
    let (want, first) = s.want("");
    put(first.folder(), &want, &Last::default());
    std::fs::write(first.folder().join(FILE), "{\"id\":").unwrap();
    let (made, fake) = start(&s, &[not_there(), volumes(&[])]);
    let why = made.unwrap_err();
    assert!(why.contains(FILE), "{why}");
    assert!(!fake.ops().iter().any(|o| o == "container.create"));
}

/// The stack was called shop when the note was written, and is called market now: the data of the container shop-db is not
/// that of market-db, which starts empty, and a reset of it lets it be.
#[test]
fn a_renamed_stack_does_not_take_the_data_of_the_old_names_container() {
    let s = Stack::new("renamed");
    let (want, first) = s.want("");
    let had: ContainerView = serde_json::from_value(container(
        &id("01d0"),
        json!({"mounts": [mount(&data(), DATA)]}),
    ))
    .unwrap();
    note(first.folder(), &want, &had, &[mount(&data(), DATA)]);
    ran(first.folder(), &want);
    let renamed = Want {
        stack: "market".into(),
        container: "market-db".into(),
        ..want.clone()
    };
    let started = |want: &Want, all: &[Value], new: &str| {
        let mut makes = container(&id(new), json!({}));
        makes["name"] = want.container.clone().into();
        let makes = on("container.create", json!({"container": makes}));
        let fake = s.engine(&[not_there(), volumes(all), makes]);
        ensure(
            fake.socket(),
            want,
            &first,
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        mounted(&fake)
    };
    let dir = first.folder();
    let both = |container: &str| {
        let kept = super::super::kept::names(dir, container).unwrap();
        [names(dir, container), kept].concat()
    };
    // It is there and used, or its container was deleted.
    for v in [unnamed(&data(), &id("01d0")), loose(&data())] {
        assert!(started(&renamed, &[v], "5ea7").is_empty());
        assert!(both("market-db").is_empty(), "a reset of it names none");
        assert_eq!(wrote(dir, Some(&renamed)), None);
    }
    assert_eq!(both("shop-db"), [data()]);
    // The old name again: its data is known.
    assert_eq!(started(&want, &[loose(&data())], "7e1d"), [data()]);
}

/// Written by a doze that did not note whose they are: one that another container uses is not this one's.
#[test]
fn notes_without_a_name_take_nothing_that_another_container_uses() {
    let s = Stack::new("nameless");
    let (_, first) = s.want("");
    let dir = first.folder();
    std::fs::create_dir_all(dir).unwrap();
    let old = json!({"id": id("01d0"), "ran": true, "mounts": [mount(&data(), DATA)]});
    std::fs::write(dir.join(FILE), old.to_string()).unwrap();
    let kept = json!([mount(&id("0b"), "/other")]);
    std::fs::write(dir.join(super::super::kept::FILE), kept.to_string()).unwrap();
    let used = [
        unnamed(&data(), &id("01d0")),
        unnamed(&id("0b"), &id("01d0")),
    ];
    let (made, fake) = start(&s, &[not_there(), volumes(&used), makes(&id("5ea7"))]);
    made.unwrap();
    assert!(mounted(&fake).is_empty());
}

/// The note of a release that did not write the container's name, and nothing else is left: it is this one's, also after a
/// try that failed when the old notes were read already.
#[test]
fn a_note_without_a_name_gives_the_volume_back_also_to_the_second_try() {
    let s = Stack::new("nameless-gone");
    let (_, first) = s.want("");
    let dir = first.folder();
    std::fs::create_dir_all(dir).unwrap();
    let old = json!({"id": id("01d0"), "ran": true, "mounts": [mount(&data(), DATA)]});
    std::fs::write(dir.join(FILE), old.to_string()).unwrap();
    let no = json!({"on": "container.create", "frames": [{"err": {"code": "internal", "message": "no"}}]});
    let (made, fake) = start(&s, &[not_there(), volumes(&[loose(&data())]), no]);
    made.unwrap_err();
    assert_eq!(mounted(&fake), [data()]);
    drop(fake);
    let (made, fake) = start(
        &s,
        &[not_there(), volumes(&[loose(&data())]), makes(&id("5ea7"))],
    );
    made.unwrap();
    assert_eq!(mounted(&fake), [data()]);
}

/// The container is there and is made again: it says its own volume, and the one that waits without a name is mounted too.
#[test]
fn a_container_made_again_has_its_volume_and_the_waiting_one_without_a_name() {
    let s = Stack::new("nameless-there");
    let (want, first) = s.want("");
    let dir = first.folder();
    std::fs::create_dir_all(dir).unwrap();
    let kept = json!([mount(&id("0b"), "/other")]);
    std::fs::write(dir.join(super::super::kept::FILE), kept.to_string()).unwrap();
    let (old, new) = (id("01d0"), id("5ea7"));
    // Of other settings than doze.hcl has now.
    let request = json!({"mounts": [mount(&data(), DATA)]});
    let all = [unnamed(&data(), &old), loose(&id("0b"))];
    let after = [unnamed(&data(), &new), unnamed(&id("0b"), &new)];
    let gone = ["container.stop", "container.remove"].map(|op| on(op, json!({"done": {}})));
    let [stop, remove] = gone;
    let (made, fake) = start(
        &s,
        &[
            there(&old, request),
            volumes(&all),
            stop,
            remove,
            makes(&new),
            volumes(&after),
        ],
    );
    made.unwrap();
    let mut has = mounted(&fake);
    has.sort();
    let mut both = [id("0b"), data()];
    both.sort();
    assert_eq!(has, both);
    let kept = super::super::kept::names(dir, &want.container).unwrap();
    assert!(
        kept.is_empty(),
        "it is mounted, and waits no more: {kept:?}"
    );
}
