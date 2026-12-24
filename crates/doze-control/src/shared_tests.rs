//! Every row of the design's table: the owner's daemon, the container there and this stack's part, and what the stack
//! says of them.
#![allow(clippy::indexing_slicing)]

use super::{Me, Owner, said, same_image};
use crate::{GoDuration, HolderView, InstanceView, Timestamp, UsedBy, words};
use std::time::{Duration, UNIX_EPOCH};

const ME: Me<'static> = Me {
    stack: "shop",
    dir: "/code/shop",
};

/// The block's own view, as the project's daemon sends it.
fn view() -> InstanceView {
    InstanceView {
        name: "db".into(),
        kind: "container".into(),
        run: "postgres:18".into(),
        state: "shared".into(),
        shared: "postgres:18".into(),
        address: "postgres-18.shared.doze:5432".into(),
        ..InstanceView::default()
    }
}

fn used_by(stack: &str, made: bool, why: &str, resetting: bool) -> UsedBy {
    UsedBy {
        stack: stack.into(),
        dir: format!("/code/{stack}"),
        made,
        why: why.into(),
        resetting,
    }
}

fn container(state: &str, mine: UsedBy) -> InstanceView {
    InstanceView {
        name: "postgres-18".into(),
        kind: "container".into(),
        run: "docker.io/library/postgres:18".into(),
        state: state.into(),
        ram: 64 << 20,
        cpu: 3.0,
        used_by: vec![used_by("market", true, "", false), mine],
        ..InstanceView::default()
    }
}

/// How the stack's row reads: the word, then what stands beside it.
fn reads(owner: Option<&InstanceView>) -> String {
    let now = UNIX_EPOCH + Duration::from_secs(1_000);
    let folded = said(
        &view(),
        ME,
        owner.map(|c| Owner {
            instances: std::slice::from_ref(c),
            idle_timeout: GoDuration::from_std(Duration::from_secs(120)),
        }),
    );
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
fn a_stack_says_what_the_owner_knows_and_its_own_part() {
    let made = || used_by("shop", true, "", false);
    let wanted = || used_by("shop", false, "", false);
    let failed = || used_by("shop", false, "exit 1: role exists", false);
    let resetting = || used_by("shop", false, "", true);
    let busy = |mine| {
        let mut c = container("active", mine);
        c.holders = vec![HolderView {
            kind: "connection".into(),
            count: 12,
            ..HolderView::default()
        }];
        c
    };
    let mut idle = container("idle", made());
    idle.idle_since = Timestamp::from_system_time(UNIX_EPOCH + Duration::from_secs(960));
    let mut off = container("reaped", made());
    off.disabled = true;
    let table = [
        (
            container("reaped", made()),
            "asleep · wakes on a connection",
        ),
        (
            container("reaped", wanted()),
            "asleep · your part is not made yet",
        ),
        (
            container("reaped", failed()),
            "setup failed · doze why says why",
        ),
        (
            container("booting", made()),
            "waking · 5432 does not listen yet",
        ),
        (
            container("booting", wanted()),
            "waking · 5432 does not listen yet",
        ),
        (
            container("booting", failed()),
            "waking · 5432 does not listen yet",
        ),
        (busy(made()), "awake · 12 connections, all stacks"),
        (idle, "dozing · sleeps in 1:20"),
        (busy(wanted()), "awake · your part is not made yet"),
        (busy(failed()), "setup failed · doze why says why"),
        (busy(resetting()), "being reset · shop’s part only"),
        (
            container("reaped", resetting()),
            "being reset · shop’s part only",
        ),
        (off, "off · turned off in Containers"),
        (container("crashing", made()), "crashing · its log says why"),
        (container("failed", failed()), "failed · its log says why"),
    ];
    for (c, want) in table {
        assert_eq!(reads(Some(&c)), want, "{} {:?}", c.state, c.used_by[1]);
    }
}

/// doze's own process for it is away, or has not taken this image up yet.
#[test]
fn with_no_owner_it_is_restarting() {
    let want = "restarting · doze is bringing it back";
    assert_eq!(reads(None), want);
    let mut other = container("active", used_by("shop", true, "", false));
    other.run = "postgres:17".into();
    assert_eq!(reads(Some(&other)), want);
}

/// Another project of the same name is not this one: its made part is not said as ours.
#[test]
fn a_part_is_told_by_its_folder() {
    let mut theirs = used_by("shop", true, "", false);
    theirs.dir = "/elsewhere/shop".into();
    assert_eq!(
        reads(Some(&container("reaped", theirs))),
        "asleep · your part is not made yet"
    );
}

#[test]
fn a_view_of_its_own_is_left_as_it_was() {
    let v = InstanceView {
        ram: 7,
        state: "active".into(),
        ..InstanceView::default()
    };
    assert_eq!(said(&v, ME, None), v);
}

#[test]
fn one_image_has_several_spellings() {
    for (a, b, same) in [
        ("postgres:18", "docker.io/library/postgres:18", true),
        ("postgres:18", "postgres:17", false),
        ("valkey/valkey:9", "docker.io/valkey/valkey:9", true),
        ("redis", "redis:latest", true),
        ("localhost:5000/pg", "localhost:5000/pg:latest", true),
        ("", "", false),
    ] {
        assert_eq!(same_image(a, b), same, "{a} {b}");
    }
}

/// Additive on the wire: a view of anything else is the bytes it was.
#[test]
fn the_new_fields_are_sent_only_when_set() {
    let text = serde_json::to_string(&InstanceView::default()).unwrap();
    assert!(!text.contains("\"shared\""));
    let text = serde_json::to_string(&used_by("shop", true, "", false)).unwrap();
    assert!(!text.contains("resetting"));
}
