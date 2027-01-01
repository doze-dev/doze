#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use super::*;
use crate::container::tests::container;
use doze_containers_proto::control::{ContainerPhase, ImageGone};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const T0: u64 = 1_796_374_800_000;
const T1: u64 = T0 + 5_000;

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn image(n: u8, used_by: &[&str]) -> ImageView {
    serde_json::from_value(json!({
        "digest": digest(n), "references": [format!("img{n}")],
        "platform": {"os": "linux", "architecture": "arm64"},
        "unique_bytes": 10, "shared_bytes": 0, "pulled_ms": 1, "used_by": used_by,
    }))
    .unwrap()
}

fn volume(name: &str) -> VolumeView {
    VolumeView {
        name: name.into(),
        bytes: 5,
        used_by: Vec::new(),
        anonymous: false,
        labels: BTreeMap::new(),
    }
}

fn reclaim(images: u8) -> DiskReclaimView {
    DiskReclaimView {
        dry_run: true,
        images: (0..images)
            .map(|n| ImageGone {
                digest: digest(n).parse().unwrap(),
                references: Vec::new(),
                bytes: 10,
            })
            .collect(),
        volumes: Vec::new(),
        bytes: 10 * u64::from(images),
    }
}

/// An event from its JSON, numbered 10, at `T1`.
fn event(mut kind: Value) -> Event {
    kind["seq"] = json!(10);
    kind["at_ms"] = json!(T1);
    serde_json::from_value(kind).unwrap()
}

fn kind(e: Value) -> Event {
    event(e)
}

fn engine(vm: &str) -> Value {
    json!({"vm": vm, "running": 1, "version": "0.1.7"})
}

fn notice(kind: &str, subject: &str, cleared: bool) -> Value {
    json!({"event": "needs-you", "code": "host", "message": "m", "kind": kind, "subject": subject,
           "cleared": cleared, "since_ms": T0})
}

fn web() -> Container {
    container("web", ContainerPhase::Running)
}

/// The engine read whole: awake, `web` running from `img1`, a volume, a notice that stands; numbered up to 7.
fn snapshot() -> Snapshot {
    let mut v = engine("awake");
    v["seq"] = json!(7);
    v["needs_you"] = json!([{"code": "host", "message": "m", "kind": "port-taken", "subject": "web",
                             "since_ms": T0}]);
    Snapshot {
        engine: serde_json::from_value(v).unwrap(),
        containers: vec![web().view],
        images: vec![image(1, &["web"])],
        volumes: vec![volume("data")],
        disk: Some(DiskView::default()),
        reclaimable: Some(reclaim(0)),
    }
}

/// The states an event may find: nothing read yet, the snapshot read, and the snapshot with a pull of two layers
/// on its way.
fn prior(name: &str) -> EngineModel {
    let mut m = EngineModel::default();
    if name == "empty" {
        return m;
    }
    m.load(snapshot(), T0);
    if name == "pulling" {
        m.apply(&kind(
            json!({"event": "pull", "step": "resolved", "layers": 2, "bytes": 1}),
        ));
    }
    m
}

/// The model in a few words, a field each, so a row of the table says only what an event moves.
#[allow(clippy::too_many_lines)] // WHY: one line a field, each read the same way
fn brief(m: &EngineModel) -> BTreeMap<&'static str, String> {
    let list = |mut v: Vec<String>| {
        v.sort();
        format!("[{}]", v.join(","))
    };
    let e = m.engine.as_ref();
    BTreeMap::from([
        ("vm", e.map_or("-".into(), |e| format!("{:?}", e.vm))),
        (
            "fp",
            e.map_or("-".into(), |e| (e.footprint_bytes >> 20).to_string()),
        ),
        ("waking", format!("{:?}", m.waking_since_ms.map(|t| t - T0))),
        (
            "c",
            list(
                m.containers
                    .iter()
                    .map(|c| {
                        let mem = c.memory_bytes.map(|b| (b >> 20).to_string());
                        let woke = c.last_wake.as_ref().map(|w| w.took_ms.to_string());
                        format!("{}:{:?}:{mem:?}:{woke:?}", c.name, c.phase)
                    })
                    .collect(),
            ),
        ),
        (
            "i",
            list(
                m.images
                    .iter()
                    .map(|i| {
                        format!(
                            "{}:{}",
                            i.references[0],
                            i.used_by.as_ref().map_or(0, Vec::len)
                        )
                    })
                    .collect(),
            ),
        ),
        (
            "v",
            list(m.volumes.iter().map(|v| v.name.clone()).collect()),
        ),
        ("disk", m.disk.map_or("-".into(), |_| "y".into())),
        (
            "reclaim",
            m.reclaimable
                .as_ref()
                .map_or("-".into(), |r| r.images.len().to_string()),
        ),
        (
            "n",
            list(
                m.notices
                    .iter()
                    .map(|n| format!("{}:{}", n.kind, n.subject))
                    .collect(),
            ),
        ),
        (
            "pull",
            m.pull.as_ref().map_or("-".into(), |p| {
                format!(
                    "{}/{}:{:?}",
                    p.pull.done.len(),
                    p.pull.layers,
                    p.ready_ms.map(|t| t - T0)
                )
            }),
        ),
        (
            "wake",
            e.and_then(|e| e.last_wake.as_ref())
                .map_or("-".into(), |w| format!("{}:{}", w.took_ms, w.cause)),
        ),
    ])
}

/// Each event kind, by name.
#[allow(clippy::too_many_lines)] // WHY: one row a kind, the table's first column
fn events() -> Vec<(&'static str, Event)> {
    let mut exited = web();
    exited.phase = ContainerPhase::Exited;
    let stats = json!({"event": "stats", "footprint_bytes": 2048u64 << 20,
        "containers": [{"id": web().id, "memory_bytes": 61u64 << 20, "cpu_usec": 1, "pids": 3}]});
    let ready = json!({"event": "pull", "step": "ready", "digest": digest(2), "references": ["img2"],
        "platform": {"os": "linux", "architecture": "arm64"}, "unique_bytes": 10, "shared_bytes": 0, "pulled_ms": 1});
    let as_event = |c: &Container| {
        let mut v = serde_json::to_value(&c.view).unwrap();
        v["event"] = json!("container");
        kind(v)
    };
    let with = |mut v: Value, k: &str| {
        v["event"] = json!(k);
        kind(v)
    };
    vec![
        ("engine, as known", with(engine("awake"), "engine")),
        (
            "engine waking",
            with(
                json!({"vm": "waking", "step": "boot", "running": 1, "version": "0.1.7"}),
                "engine",
            ),
        ),
        (
            "container new",
            as_event(&container("db", ContainerPhase::Running)),
        ),
        ("container changed", as_event(&exited)),
        (
            "container removed",
            kind(json!({"event": "container-removed", "id": web().id})),
        ),
        (
            "container removed, unknown",
            kind(json!({"event": "container-removed", "id": "nope"})),
        ),
        (
            "image new",
            with(serde_json::to_value(image(2, &[])).unwrap(), "image"),
        ),
        (
            "image changed",
            with(serde_json::to_value(image(1, &[])).unwrap(), "image"),
        ),
        (
            "image removed",
            kind(json!({"event": "image-removed", "digest": digest(1)})),
        ),
        (
            "volume new",
            with(serde_json::to_value(volume("cache")).unwrap(), "volume"),
        ),
        (
            "volume removed",
            kind(json!({"event": "volume-removed", "name": "data"})),
        ),
        (
            "disk",
            kind(json!({"event": "disk", "disk": DiskView::default(), "reclaimable": reclaim(1)})),
        ),
        (
            "notice raised",
            kind(notice("container-keeps-exiting", "web", false)),
        ),
        ("notice cleared", kind(notice("port-taken", "web", true))),
        ("pull failed", kind(notice("pull-failed", "img9", false))),
        (
            "pull resolved",
            kind(json!({"event": "pull", "step": "resolved", "layers": 3, "bytes": 1})),
        ),
        ("pull ready", kind(ready)),
        (
            "wake, the engine's",
            kind(json!({"event": "wake", "cause": "docker run", "took_ms": 431})),
        ),
        (
            "wake, a container's",
            kind(json!({"event": "wake", "cause": "port", "took_ms": 702, "container": "web"})),
        ),
        ("stats", kind(stats)),
        (
            "exec exited",
            kind(json!({"event": "exec-exited", "stream": "t", "exit_code": 0})),
        ),
        ("unknown", kind(json!({"event": "something-newer"}))),
    ]
}

/// What each event moves, from each prior state: `None` is nothing (the fold says it changed nothing); otherwise
/// the fields of [`brief`] that move, and what to.
fn moves(prior: &str, event: &str) -> Option<Vec<(&'static str, &'static str)>> {
    let empty = prior == "empty";
    let pulling = prior == "pulling";
    let m: Vec<(&str, &str)> = match event {
        "engine, as known" if empty => vec![("vm", "Awake"), ("fp", "0")],
        "engine waking" if empty => vec![("vm", "Waking"), ("fp", "0"), ("waking", "Some(5000)")],
        "engine waking" => vec![("vm", "Waking"), ("waking", "Some(5000)")],
        "container new" if empty => vec![("c", "[db:Running:None:None]")],
        "container new" => vec![("c", "[db:Running:None:None,web:Running:None:None]")],
        "container changed" => vec![("c", "[web:Exited:None:None]")],
        "container removed" if !empty => vec![("c", "[]")],
        "image new" if empty => vec![("i", "[img2:0]")],
        "image new" => vec![("i", "[img1:1,img2:0]")],
        "image changed" => vec![("i", "[img1:0]")],
        "image removed" if !empty => vec![("i", "[]")],
        "volume new" if empty => vec![("v", "[cache]")],
        "volume new" => vec![("v", "[cache,data]")],
        "volume removed" if !empty => vec![("v", "[]")],
        "disk" if empty => vec![("disk", "y"), ("reclaim", "1")],
        "disk" => vec![("reclaim", "1")],
        "notice raised" if empty => vec![("n", "[container-keeps-exiting:web]")],
        "notice raised" => vec![("n", "[container-keeps-exiting:web,port-taken:web]")],
        "notice cleared" if !empty => vec![("n", "[]")],
        "pull failed" if empty => vec![("n", "[pull-failed:img9]")],
        "pull failed" if pulling => vec![("n", "[port-taken:web,pull-failed:img9]"), ("pull", "-")],
        "pull failed" => vec![("n", "[port-taken:web,pull-failed:img9]")],
        "pull resolved" => vec![("pull", "0/3:None")],
        "pull ready" if pulling => vec![("pull", "0/2:Some(5000)")],
        "pull ready" => vec![("pull", "0/0:Some(5000)")],
        "wake, the engine's" if !empty => vec![("wake", "431:docker run")],
        "wake, a container's" if !empty => vec![("c", "[web:Running:None:Some(\"702\")]")],
        "stats" if !empty => vec![("c", "[web:Running:Some(\"61\"):None]"), ("fp", "2048")],
        _ => return None,
    };
    Some(m)
}

/// The state table: every event kind from every prior state, what it moves and nothing else; the next event
/// expected after it; and the same event again (a replay from `seq`) changes nothing.
#[test]
fn each_event_kind_from_each_state_moves_what_it_says_and_a_replay_nothing() {
    for p in ["empty", "loaded", "pulling"] {
        for (name, e) in events() {
            let mut m = prior(p);
            let mut want = brief(&m);
            let said = moves(p, name);
            for (field, to) in said.iter().flatten() {
                want.insert(field, (*to).to_owned());
            }
            assert_eq!(
                m.apply(&e),
                said.is_some(),
                "{p} · {name}: whether it changed"
            );
            assert_eq!(brief(&m), want, "{p} · {name}");
            assert_eq!(m.next, Some(11), "{p} · {name}: the next event expected");
            let once = m.clone();
            assert!(!m.apply(&e), "{p} · {name}: a replay changes nothing");
            assert_eq!(m, once, "{p} · {name}: a replay");
        }
    }
}

/// A snapshot replaces what was known, brings the notices that stand (the view's copy kept equal to them),
/// says where the events follow from, and keeps a pull on its way (no list says pulls).
#[test]
fn a_snapshot_replaces_everything_but_a_pull_and_says_where_to_follow_from() {
    let mut m = prior("pulling");
    m.apply(&kind(json!({"event": "container-removed", "id": web().id})));
    m.load(snapshot(), T1);
    let e = m.engine.as_ref().unwrap();
    assert!(e.needs_you == m.notices && e.seq.is_none(), "{e:?}");
    assert_eq!(m.notices.len(), 1);
    assert_eq!((m.containers.len(), m.next), (1, Some(7)));
    assert_eq!(m.pull.as_ref().unwrap().pull.layers, 2);
    // A later view of the engine does not take the notices back: the events keep them.
    assert!(!m.set_engine(serde_json::from_value(engine("awake")).unwrap(), T1));
    assert_eq!(m.notices.len(), 1);
}

/// A wake's start is dated once, by the first view that says it wakes, and forgotten when it ends.
#[test]
fn a_wake_is_dated_by_its_first_view() {
    let mut m = prior("loaded");
    let waking = |step: &str| {
        serde_json::from_value(
            json!({"vm": "waking", "step": step, "running": 1, "version": "0.1.7"}),
        )
        .unwrap()
    };
    assert!(m.set_engine(waking("boot"), T0 + 1));
    assert!(m.set_engine(waking("agent"), T0 + 2));
    assert_eq!(m.waking_since_ms, Some(T0 + 1), "a step is not a new wake");
    assert!(m.set_engine(serde_json::from_value(engine("awake")).unwrap(), T0 + 3));
    assert_eq!(m.waking_since_ms, None);
}

/// A finished pull is said a moment longer, then not; one in flight always.
#[test]
fn a_finished_pull_is_shown_a_moment() {
    let mut m = prior("pulling");
    assert!(m.pull_shown(T1 + 60_000, 3_000).is_some(), "in flight");
    m.apply(
        &events()
            .into_iter()
            .find(|(n, _)| *n == "pull ready")
            .unwrap()
            .1,
    );
    assert!(m.pull_shown(T1 + 2_999, 3_000).is_some());
    assert!(m.pull_shown(T1 + 3_000, 3_000).is_none());
}

/// The snapshot is read in the order that makes it gap-free (the engine's view, with its `seq`, first); the disk's
/// figures may fail, the lists may not.
#[test]
fn a_snapshot_reads_the_engine_first_and_tolerates_the_disk() {
    let s = snapshot();
    let mut asked = Vec::new();
    let read = Snapshot::read(|op| {
        asked.push(
            format!("{op:?}")
                .split([' ', '{'])
                .next()
                .unwrap()
                .to_owned(),
        );
        Ok(match op {
            Op::EngineStatus => Answer::Engine(s.engine.clone()),
            Op::ContainerList => Answer::Containers(s.containers.clone()),
            Op::ImageList => Answer::Images(s.images.clone()),
            Op::VolumeList => Answer::Volumes(s.volumes.clone()),
            _ => return Err(Fault::new(ErrorCode::Internal, "no disk here")),
        })
    })
    .unwrap();
    assert_eq!(asked[0], "EngineStatus");
    assert_eq!(asked.len(), 6);
    assert_eq!((read.disk, read.reclaimable), (None, None));
    assert_eq!(read.containers, s.containers);
    let refused = Snapshot::read(|op| match op {
        Op::EngineStatus => Ok(Answer::Engine(s.engine.clone())),
        _ => Err(Fault::new(ErrorCode::Internal, "gone")),
    });
    assert!(
        refused.is_err(),
        "a list that does not answer is no snapshot"
    );
}

#[test]
fn a_clean_up_without_volumes_is_the_dry_runs_images_alone() {
    let mut all = reclaim(2);
    all.volumes
        .push(doze_containers_proto::control::VolumeGone {
            name: "data".into(),
            bytes: 7,
            last_used_ms: None,
        });
    all.bytes += 7;
    let images = images_only(&all);
    assert_eq!(
        (images.images.len(), images.volumes.len(), images.bytes),
        (2, 0, 20)
    );
}

/// What doze told of a container stays when the engine says it again, but not that it rests once it has moved: it may end by
/// itself next.
#[test]
fn what_was_told_of_a_container_outlives_its_next_view() {
    let mut m = prior("known");
    let mut stopped = web().view;
    stopped.phase = ContainerPhase::Exited;
    stopped.stopped_by = Some("doze".into());
    let say = |m: &mut EngineModel, v: &ContainerView| {
        let mut e = serde_json::to_value(v).unwrap();
        e["event"] = json!("container");
        m.apply(&kind(e));
        m.containers.iter().find(|c| c.id == v.id).unwrap().clone()
    };
    say(&mut m, &stopped);
    m.containers[0].told = Told {
        port: Some(28_918),
        rests: true,
        at_localhost: false,
    };
    stopped.wakes = 9;
    let same = say(&mut m, &stopped);
    assert_eq!(crate::container::state(&same), "asleep");
    let up = say(&mut m, &web().view);
    assert_eq!((up.told.port, up.told.rests), (Some(28_918), false));
    let ended = say(&mut m, &stopped);
    assert_eq!(crate::container::state(&ended), "exited");
}

/// How often a container failed is in a notice alone, which a first reading brings with it.
#[test]
fn a_first_reading_tells_which_container_keeps_failing() {
    let mut s = snapshot();
    let details = json!({"times": "3"});
    let mut n = notice("container-keeps-exiting", &s.containers[0].id, false);
    n["details"] = details;
    s.engine.needs_you = vec![serde_json::from_value(n).unwrap()];
    let mut m = EngineModel::default();
    m.load(s, T0);
    assert_eq!(m.containers[0].failures, 3);
}
