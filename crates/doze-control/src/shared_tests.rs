//! Every state the owner's daemon can say of a shared container, and what a stack that uses it says then.
#![allow(clippy::indexing_slicing)]

use super::{Owner, Stands, said};
use crate::{DiffersView, GoDuration, HolderView, InstanceView, PortView, Timestamp, words};
use std::time::{Duration, UNIX_EPOCH};

/// The block's own view, as the project's daemon sends it.
fn view() -> InstanceView {
    InstanceView {
        name: "db".into(),
        kind: "container".into(),
        run: "postgres:18".into(),
        state: "shared".into(),
        shared: "postgres-18".into(),
        address: "postgres-18.shared.doze:5432".into(),
        ..InstanceView::default()
    }
}

fn container(state: &str) -> InstanceView {
    InstanceView {
        name: "postgres-18".into(),
        kind: "container".into(),
        run: "postgres:18".into(),
        state: state.into(),
        ram: 64 << 20,
        cpu: 3.0,
        ..InstanceView::default()
    }
}

/// How the stack's row reads: the word, then what stands beside it.
fn reads(owner: &[InstanceView]) -> String {
    reads_of(&view(), owner)
}

fn reads_of(view: &InstanceView, owner: &[InstanceView]) -> String {
    reads_as(view, true, &Stands::Answers, owner)
}

fn owner<'a>(stands: &'a Stands, instances: &'a [InstanceView]) -> Owner<'a> {
    Owner {
        stands,
        instances,
        idle_timeout: GoDuration::from_std(Duration::from_secs(120)),
    }
}

fn reads_as(view: &InstanceView, runs: bool, stands: &Stands, its: &[InstanceView]) -> String {
    let now = UNIX_EPOCH + Duration::from_secs(1_000);
    let folded = said(view, runs, owner(stands, its));
    let snap = words::snapshot(Duration::ZERO, std::slice::from_ref(&folded));
    let v = &snap.instances[0];
    assert_eq!(
        (v.ram, folded.cpu),
        (0, 0.0),
        "its memory is not the stack's"
    );
    format!(
        "{} · {}",
        doze_display::look(v).word(),
        doze_display::because(v, &snap, now)
    )
}

#[test]
fn a_stack_says_what_the_owner_knows() {
    let mut busy = container("active");
    busy.holders = vec![HolderView {
        kind: "connection".into(),
        count: 12,
        ..HolderView::default()
    }];
    let mut used = container("idle");
    used.holders = vec![HolderView {
        kind: "session".into(),
        name: "a command run in it has not ended".into(),
        ..HolderView::default()
    }];
    let mut idle = container("idle");
    idle.idle_since = Timestamp::from_system_time(UNIX_EPOCH + Duration::from_secs(960));
    let mut off = container("reaped");
    off.disabled = true;
    let mut waits = container("active");
    waits.waits_for = vec![crate::ShareProject {
        name: "market".into(),
        dir: "/code/market".into(),
    }];
    let table = [
        (waits, "waiting · for market to stop its apps"),
        (container("reaped"), "asleep · wakes on a connection"),
        (container("booting"), "waking · 5432 does not listen yet"),
        (busy, "awake · 12 connections, all stacks"),
        (used, "dozing · a command run in it has not ended"),
        (idle, "dozing · sleeps in 1:20"),
        (off, "off · turned off in Containers"),
        (container("crashing"), "crashing · it did not say why"),
        (container("failed"), "failed · it did not say why"),
    ];
    for (c, want) in table {
        assert_eq!(reads(std::slice::from_ref(&c)), want, "{}", c.state);
    }
}

/// Its data is copied or replaced where it runs: every stack that uses it says so.
#[test]
fn what_keeps_it_asleep_is_said_by_each_stack() {
    let doing = "putting back what a stopped restore left";
    // One that a restore held, and one whose restore was gone before its daemon started.
    for by in ["doze restore, pid 7", ""] {
        let mut c = container("reaped");
        c.kept_asleep_by = by.into();
        c.kept_asleep_while = doing.into();
        let its = std::slice::from_ref(&c);
        let folded = said(&view(), true, owner(&Stands::Answers, its));
        assert_eq!(folded.kept_asleep_by, by);
        assert_eq!(folded.kept_asleep_while, doing);
    }
}

/// Started without it: why stands on the stack's own view, and is what it says whatever the container does. With none of
/// its own, the container's error is the one to read.
#[test]
fn a_stacks_own_error_stands_before_the_containers() {
    let why =
        "market uses the shared container \"postgres-18\" with other settings: command differs";
    let mut own = view();
    own.last_error = why.into();
    let mut failed = container("failed");
    failed.last_error = "exit status 1".into();
    let of = |c: &'static str| {
        (
            c,
            if c == "failed" {
                failed.clone()
            } else {
                container(c)
            },
        )
    };
    for (state, c) in ["active", "idle", "reaped", "booting", "failed"].map(of) {
        let all = std::slice::from_ref(&c);
        assert_eq!(reads_of(&own, all), format!("refused · {why}"), "{state}");
        let o = owner(&Stands::Answers, all);
        assert_eq!(said(&own, true, o).last_error, why, "{state}");
        assert_eq!(said(&view(), true, o).last_error, c.last_error, "{state}");
    }
    for stands in all_stands() {
        let read = reads_as(&own, true, &stands, &[]);
        assert_eq!(read, format!("refused · {why}"), "{stands:?}");
    }
}

fn all_stands() -> [Stands; 6] {
    [
        Stands::Answers,
        Stands::Stopped,
        Stands::Crashed,
        Stands::Unread("no permission".into()),
        Stands::Silent("it runs but does not answer\nkill it".into()),
        Stands::Away,
    ]
}

/// Every way doze's own daemon can stand, for a stack that runs and one that does not, with the container on its record
/// and without. "restarting" is said only while something does bring it back; what was stopped says what starts it.
#[test]
fn restarting_is_said_only_while_something_brings_it_back() {
    const BACK: &str = "restarting · doze is bringing it back";
    const STOPPED: &str = "stopped · starts with the app that needs it";
    const ITS: &str = "asleep · wakes on a connection";
    const WHY: &str = "unknown · no permission";
    // (how it stands, [runs and known, runs, known, neither])
    let table = [
        (Stands::Answers, [ITS, BACK, ITS, BACK]),
        (Stands::Away, [BACK, BACK, ITS, BACK]),
        (Stands::Crashed, [BACK, BACK, ITS, STOPPED]),
        (Stands::Stopped, [STOPPED, STOPPED, ITS, STOPPED]),
        (Stands::Unread("no permission".into()), [WHY; 4]),
        (
            Stands::Silent("it runs but does not answer\nkill it".into()),
            ["unknown · it runs but does not answer"; 4],
        ),
    ];
    assert_eq!(table.clone().map(|(s, _)| s).len(), all_stands().len());
    let mut other = container("active");
    other.name = "postgres-17".into();
    for (stands, wants) in table {
        let cases = [(true, true), (true, false), (false, true), (false, false)];
        for ((runs, known), want) in cases.into_iter().zip(wants) {
            let its = if known {
                container("reaped")
            } else {
                other.clone()
            };
            let read = reads_as(&view(), runs, &stands, &[its]);
            assert_eq!(read, want, "{stands:?}, runs {runs}, known {known}");
        }
    }
}

/// The desktop app has the words of an error and not the error.
#[test]
fn the_words_of_a_silent_daemon_are_known_again() {
    let silent = crate::Error::NoHello("it said nothing for 5s".into()).to_string();
    assert!(crate::Error::says_silence(&silent));
    let gone = crate::Error::Connect(std::io::ErrorKind::ConnectionRefused.into()).to_string();
    assert!(!crate::Error::says_silence(&gone));
    let said = super::silence(Some(std::process::id()), "it said nothing for 5s");
    assert!(
        said.contains("does not answer: it said") && said.contains("kill -9"),
        "{said}"
    );
    assert!(!said.contains("doze down"), "{said}");
}

/// Two of one image are two containers: each stack is told of the one it names.
#[test]
fn two_of_one_image_are_told_apart_by_name() {
    let mut analytics = container("active");
    analytics.name = "analytics".into();
    let ours = container("reaped");
    let want = "asleep · wakes on a connection";
    assert_eq!(reads(&[analytics.clone(), ours.clone()]), want);
    assert_eq!(reads(&[ours, analytics]), want);
}

#[test]
fn a_view_of_its_own_is_left_as_it_was() {
    let v = InstanceView {
        ram: 7,
        state: "active".into(),
        ..InstanceView::default()
    };
    for stands in all_stands() {
        assert_eq!(said(&v, true, owner(&stands, &[])), v);
    }
}

/// Additive on the wire: a view of anything else is the bytes it was, and a refusal that no older reader sees.
#[test]
fn the_new_fields_are_sent_only_when_set() {
    let text = serde_json::to_string(&InstanceView::default()).unwrap();
    assert!(!text.contains("\"shared\""));
    let text = serde_json::to_string(&crate::Response::default()).unwrap();
    assert!(!text.contains("differs"));
    let sent = serde_json::json!({"instance": "db", "name": "postgres-18", "projects": [{"name": "market", "dir": "/code/market"}], "settings": ["memory"]});
    let d: DiffersView = serde_json::from_value(sent.clone()).unwrap();
    assert_eq!(serde_json::to_value(&d).unwrap(), sent);
}

/// Whether a port listens is the owner's to say; the block's name in the sentence is this stack's own.
#[test]
fn a_port_that_nothing_opens_is_said_under_the_stacks_own_name() {
    let port = |unopened| PortView {
        name: "web".into(),
        unopened,
        ..PortView::default()
    };
    let mut mine = view();
    mine.ports = vec![port(0)];
    for (state, unopened) in [("active", 8080), ("active", 0), ("reaped", 0)] {
        let mut its = container(state);
        its.ports = vec![port(unopened)];
        let folded = said(&mine, true, owner(&Stands::Answers, &[its]));
        let remark = folded.ports[0].remark(&folded.name);
        assert_eq!(remark.is_some(), unopened != 0, "{state}");
        if let Some(said) = remark {
            assert!(
                said.starts_with("db is up") && said.contains("8080"),
                "{said}"
            );
        }
    }
    let away = said(&mine, true, owner(&Stands::Away, &[]));
    assert_eq!(away.ports[0].unopened, 0);
}
