//! One word per state, on every surface. Each row is a phase the daemon sends with the intents it sends beside it
//! (`disabled`, `paused`, `tainted`, a task's record); the CLI's table and tree, `status --json`, `why`, the app's
//! overview row and the tray's service line must all say the row's word and glyph, which only `doze_display::look`
//! chooses. Then the checks that read "is it off" and "is it up" from the same verdict.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use super::{Report, glyph, state_cell};
use crate::paint::Paint;
use doze_control::{InstanceView, Snapshot, TaskView};
use doze_desk::attention::Attention;
use doze_desk::{Conn, StackKey, StackView};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000)
}

/// An instance in phase `state`, set up by `with`.
fn one(name: &str, state: &str, with: impl FnOnce(&mut InstanceView)) -> InstanceView {
    let mut v = InstanceView {
        name: name.into(),
        kind: "module".into(),
        engine: "postgres".into(),
        state: state.into(),
        declared: true,
        ..InstanceView::default()
    };
    with(&mut v);
    v
}

fn task(name: &str, result: &str) -> InstanceView {
    one(name, "done", |v| {
        v.kind = "task".into();
        v.engine = "process".into();
        v.task = Some(TaskView {
            result: result.into(),
            ..TaskView::default()
        });
    })
}

/// Every phase × intent that has read differently somewhere, and the one word each must read as.
fn table() -> Vec<(InstanceView, &'static str, &'static str)> {
    vec![
        (one("awake", "active", |_| {}), "awake", "●"),
        (one("dozing", "idle", |_| {}), "dozing", "◐"),
        (one("waking", "booting", |_| {}), "waking", "◌"),
        (one("asleep", "reaped", |_| {}), "asleep", "·"),
        (one("blank", "", |_| {}), "asleep", "·"),
        (one("off", "reaped", |v| v.disabled = true), "off", "○"),
        (one("off-up", "active", |v| v.disabled = true), "off", "○"),
        (
            one("paused", "reaped", |v| {
                (v.disabled, v.paused) = (true, true)
            }),
            "paused",
            "⊘",
        ),
        (task("done", "done"), "done", "✓"),
        (task("task-failed", "failed"), "failed", "✗"),
        (
            one("tainted", "active", |v| v.tainted = true),
            "tainted",
            "!",
        ),
        (
            one("tainted-asleep", "reaped", |v| v.tainted = true),
            "tainted",
            "!",
        ),
        (
            one("crashing", "crashing", |v| {
                (v.restart_count, v.restart_max) = (2, 5)
            }),
            "crashing",
            "✗",
        ),
        (one("failed", "failed", |_| {}), "failed", "✗"),
        (
            one("failed-tainted", "failed", |v| v.tainted = true),
            "failed",
            "✗",
        ),
    ]
}

fn snapshot() -> Snapshot {
    Snapshot {
        idle_timeout: doze_control::GoDuration(300_000_000_000),
        instances: table().into_iter().map(|(v, _, _)| v).collect(),
        ..Snapshot::default()
    }
}

fn stack(snap: &Snapshot) -> StackView {
    let mut st = StackView::new(StackKey::new("looks-1"));
    (st.name, st.dir, st.running) = ("looks".into(), "/code/looks".into(), true);
    st.link.conn = Conn::Live;
    st.idle_timeout = Duration::from_secs(300);
    st.instances = Arc::new(snap.instances.clone());
    st
}

#[test]
fn every_surface_says_the_same_word_for_every_phase_and_intent() {
    let p = Paint::new(false);
    let snap = snapshot();
    let report = Report::of(&snap, now());
    let json = serde_json::to_value(report.json()).unwrap();
    let st = stack(&snap);
    let home = doze_desk::overview::home(&st, now());
    let rows: Vec<_> = home.groups.iter().flat_map(|g| &g.rows).collect();
    for (v, word, mark) in table() {
        let n = &v.name;
        assert_eq!(doze_control::words::look(&v).word(), word, "{n}: look");
        assert_eq!(glyph(&v, p), mark, "{n}: the table's glyph");
        let cell = state_cell(&v, p);
        assert_eq!(cell.split(' ').next(), Some(word), "{n}: the table's cell");
        let svc = json["services"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == *n)
            .unwrap();
        assert_eq!(svc["word"], word, "{n}: status --json word");
        let phase = if v.state.is_empty() {
            "reaped"
        } else {
            &v.state
        };
        assert_eq!(svc["state"], phase, "{n}: status --json keeps the phase");
        let why = crate::cmd::why::Why::of(n, Some((v.clone(), String::new())), Vec::new());
        assert_eq!(
            serde_json::to_value(&why).unwrap()["state"],
            word,
            "{n}: why"
        );
        let row = rows.iter().find(|r| r.name == *n).unwrap();
        assert_eq!(
            (row.look.word, row.look.glyph),
            (word, mark),
            "{n}: the app's row"
        );
    }
    // The crashing cell keeps its restarts after the word.
    let crashing = table()
        .into_iter()
        .find(|(v, _, _)| v.name == "crashing")
        .unwrap()
        .0;
    assert_eq!(state_cell(&crashing, p), "crashing 2/5");
}

#[test]
fn the_tray_lists_every_service_in_the_words_word() {
    // The tray shows a few services per stack, so one stack per row: each is shown.
    for (v, word, mark) in table() {
        let snap = Snapshot {
            instances: vec![v.clone()],
            ..Snapshot::default()
        };
        let st = stack(&snap);
        let tray = doze_desk::tray::build(std::slice::from_ref(&st), now());
        let menu = doze_desk::tray::text(&doze_desk::tray::menu(
            &tray,
            &Attention::default(),
            std::slice::from_ref(&st),
            &|_| None,
        ));
        let line = format!("{mark}  {}   ·   {word}  ▸", v.name);
        assert!(
            menu.lines().any(|l| l.trim() == line),
            "{}: no {line:?} in the tray:\n{menu}",
            v.name
        );
    }
}

#[test]
fn a_restart_warns_that_off_is_lost_and_sync_leaves_off_out() {
    let snap = snapshot();
    let lost = crate::cmd::reread::lost(&snap);
    assert!(lost.contains(&"off being off".to_owned()), "{lost:?}");
    assert!(lost.contains(&"off-up being off".to_owned()), "{lost:?}");
    // Paused is doze.hcl's own: a restart reads it again, so nothing is lost.
    assert!(!lost.iter().any(|l| l.starts_with("paused")), "{lost:?}");
    let plan = serde_json::to_string(&crate::cmd::sync::plan(&snap, &[], "")).unwrap();
    assert!(
        !plan.contains("\"off\"") && !plan.contains("off-up"),
        "{plan}"
    );
    assert!(
        plan.contains("awake"),
        "an on module is still listed: {plan}"
    );
}

#[test]
fn only_what_is_up_is_remembered_as_started() {
    let snap = snapshot();
    let mut got = crate::cmd::remember::awake_names(Some(&snap));
    got.sort();
    // Failed, crashing, done and asleep are not awake; off is not, even while its process ends.
    assert_eq!(got, ["awake", "dozing", "tainted", "waking"]);
}
