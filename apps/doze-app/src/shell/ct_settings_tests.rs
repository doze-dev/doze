//! The Engine page's settings against the scripted engine on a real socket: read once when the page opens and
//! again only when the engine's VM changes phase (never while the page sits open); a pressed size asks one change
//! and shows the engine's answer, the waiting note with it; a sheet says what it cannot read and what the engine
//! refuses under its field and stays open, then closes on a change and says it; and an engine too old for settings
//! is said once, with no control.

use doze_desk::containers::Pane;
use doze_desk::containers::fixtures::day;
use doze_desk::containers::settings::{Cards, Known};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::super::Root;
use super::super::tests::over;
use super::{click, line, until, window_on};
use crate::containers::{ContainersView, Shown};

fn kept(memory_mb: Option<u32>, restart: bool, pool: &str) -> Value {
    json!({"memory_mb": memory_mb, "memory_auto_mb": 12288, "memory_host_mb": 16384, "cpus_host": 8,
        "restart": restart, "sized": true, "address_pool": pool, "address_pool_default": "172.17.0.0/12"})
}

/// The day's engine, answering the settings' ops as `settings` says.
fn script(settings: &[Value]) -> String {
    let state = day();
    let done = json!([{"ok": {"done": {}}}]);
    let mut lines = vec![
        json!({"hello": {"proto": 1, "version": "0.1.2"}}).to_string(),
        line("engine.status", json!([{"ok": {"engine": state.engine}}])),
        line(
            "container.list",
            json!([{"ok": {"containers": state.containers}}]),
        ),
        line("image.list", json!([{"ok": {"images": []}}])),
        line("volume.list", json!([{"ok": {"volumes": []}}])),
        line(
            "disk.usage",
            json!([{"ok": {"disk": {"images_bytes": 1, "containers_bytes": 2, "volumes_bytes": 3,
                "build_cache_bytes": 0, "logs_bytes": 4, "reclaimable_bytes": 0}}}]),
        ),
        line(
            "disk.reclaim",
            json!([{"ok": {"reclaimed": {"dry_run": true, "images": [], "bytes": 0}}}]),
        ),
        line("events", done.clone()),
        line("stats", done),
    ];
    lines.extend(settings.iter().map(Value::to_string));
    lines.join("\n")
}

fn reads(engine: &super::Engine) -> usize {
    let ops = engine.fake.ops();
    ops.iter().filter(|o| *o == "engine.settings").count()
}

fn cards(c: &Entity<ContainersView>, vcx: &mut VisualTestContext) -> Cards {
    vcx.update(|_, cx| match &c.read(cx).shown {
        Shown::Engine(Some(p)) => p.settings.clone(),
        _ => panic!("not the Engine page"),
    })
}

/// Shows the Engine page and lets the app run until its settings are `ok`.
fn engine_page(
    c: &Entity<ContainersView>,
    vcx: &mut VisualTestContext,
    what: &str,
    ok: impl Fn(&Cards) -> bool,
) -> Cards {
    vcx.update(|_, cx| c.update(cx, |v, cx| v.show(Pane::Engine, cx)));
    settled(c, vcx, what, ok)
}

fn settled(
    c: &Entity<ContainersView>,
    vcx: &mut VisualTestContext,
    what: &str,
    ok: impl Fn(&Cards) -> bool,
) -> Cards {
    until(what, || {
        // What the hub's batch does when the engine's state moves (`Root::apply_containers_door`).
        vcx.update(|_, cx| c.update(cx, |v, cx| v.refresh(cx)));
        vcx.run_until_parked();
        ok(&cards(c, vcx))
    });
    cards(c, vcx)
}

fn known(cards: Cards) -> Known {
    match cards {
        Cards::Known(k) => *k,
        other => panic!("no cards: {other:?}"),
    }
}

fn form_error(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Option<(String, String)> {
    vcx.update(|_, cx| {
        let form = root.read(cx).form()?;
        form.read(cx).form.error.clone()
    })
}

fn fill(root: &Entity<Root>, vcx: &mut VisualTestContext, text: &str) {
    vcx.update(|window, cx| {
        let form = root.read(cx).form().unwrap();
        form.update(cx, |f, cx| {
            f.type_in("value", text, window, cx);
            f.submit(cx);
        });
    });
}

#[gpui::test]
fn settings_are_read_on_opening_and_on_a_phase_change_and_a_pressed_size_waits(
    cx: &mut TestAppContext,
) {
    let pool = "172.17.0.0/12";
    let (engine, _src, _root, c, vcx) = window_on(
        cx,
        "setread",
        &script(&[
            json!({"on": "engine.settings", "frames": [{"ok": {"settings": kept(None, false, pool)}}]}),
            json!({"on": "engine.configure", "when": {"memory_mb": 8192},
                "frames": [{"ok": {"settings": kept(Some(8192), true, pool)}}]}),
            json!({"on": "engine.settings", "repeat": true,
                "frames": [{"ok": {"settings": kept(Some(8192), false, pool)}}]}),
        ]),
    );
    assert_eq!(reads(&engine), 0, "the list reads no settings");
    let k = known(engine_page(&c, vcx, "the settings read", |s| {
        matches!(s, Cards::Known(_))
    }));
    assert_eq!(k.waits, []);
    assert_eq!(reads(&engine), 1);
    // The page sits open: looking again reads nothing.
    for _ in 0..5 {
        vcx.update(|_, cx| c.update(cx, |v, cx| v.refresh(cx)));
        vcx.run_until_parked();
    }
    assert_eq!(reads(&engine), 1, "no read while the page sits open");
    // 8 GB pressed: one change, and the answer's waiting note with the page's own Sleep now.
    let eight = k.sizes[0]
        .choices
        .iter()
        .find(|c| c.word == "8 GB")
        .unwrap();
    let change = eight.change.clone();
    vcx.update(|_, cx| c.update(cx, |v, cx| v.change_setting(change, cx)));
    let k = known(settled(
        &c,
        vcx,
        "the answer shown",
        |s| matches!(s, Cards::Known(k) if !k.waits.is_empty()),
    ));
    assert_eq!(k.sizes[0].value, "up to 8 GB");
    assert!(vcx.debug_bounds("ct-limit-sleep").is_some(), "Sleep now");
    assert_eq!(
        reads(&engine),
        1,
        "the answer is the settings: not read again"
    );
    // The VM sleeps: the size that waited is in force, so the settings are read again, once.
    let mut asleep = serde_json::to_value(&day().engine).unwrap();
    asleep["vm"] = json!("asleep");
    asleep["event"] = json!("engine");
    asleep["seq"] = json!(50);
    asleep["at_ms"] = json!(1);
    until("the events stream", || engine.fake.open("events") > 0);
    assert_eq!(engine.fake.push("events", &json!({"event": asleep})), 1);
    let k = known(settled(
        &c,
        vcx,
        "the wait over",
        |s| matches!(s, Cards::Known(k) if k.waits.is_empty()),
    ));
    assert_eq!(k.sizes[0].value, "up to 8 GB");
    assert_eq!(reads(&engine), 2);
    let ops = engine.fake.ops();
    assert_eq!(
        ops.iter().filter(|o| *o == "engine.configure").count(),
        1,
        "{ops:?}"
    );
}

#[gpui::test]
fn a_sheet_says_what_is_wrong_under_its_field_and_closes_on_a_change(cx: &mut TestAppContext) {
    let (engine, _src, root, c, vcx) = window_on(
        cx,
        "setsheet",
        &script(&[
            json!({"on": "engine.settings", "repeat": true,
                "frames": [{"ok": {"settings": kept(None, false, "172.17.0.0/12")}}]}),
            json!({"on": "engine.configure", "when": {"address_pool": "8.8.0.0/16"},
                "frames": [{"err": {"code": "invalid", "message": "8.8.0.0/16 is not a private range"}}]}),
            json!({"on": "engine.configure", "when": {"address_pool": "10.210.0.0/16"},
                "frames": [{"ok": {"settings": kept(None, false, "10.210.0.0/16")}}]}),
        ]),
    );
    engine_page(&c, vcx, "the settings read", |s| {
        matches!(s, Cards::Known(_))
    });
    click("ct-net-addresses", vcx);
    assert_eq!(
        over(&root, vcx),
        "form",
        "Change… opens a sheet over the page"
    );
    let held = vcx.update(|_, cx| {
        let form = root.read(cx).form().unwrap();
        let f = &form.read(cx).form;
        (f.action.label.clone(), f.value(0).to_owned())
    });
    assert_eq!(held, ("Address range".to_owned(), "default".to_owned()));
    // The engine's refusal: under the field, the sheet still open.
    fill(&root, vcx, "8.8.0.0/16");
    until("the refusal", || {
        vcx.run_until_parked();
        form_error(&root, vcx).is_some()
    });
    assert_eq!(
        form_error(&root, vcx),
        Some((
            "value".to_owned(),
            "8.8.0.0/16 is not a private range.".to_owned()
        ))
    );
    assert_eq!(over(&root, vcx), "form");
    // A range it takes: the sheet goes, the foot says the row, the card shows it.
    fill(&root, vcx, "10.210.0.0/16");
    until("the sheet closed", || {
        vcx.run_until_parked();
        over(&root, vcx).is_empty()
    });
    let said: Vec<String> = vcx.update(|_, cx| {
        let acts = root.read(cx).acts.read(cx);
        acts.notices.recent().map(|n| n.text.clone()).collect()
    });
    assert!(
        said.iter().any(|s| s == "Addresses: 10.210.0.0/16"),
        "{said:?}"
    );
    let k = known(cards(&c, vcx));
    assert_eq!(k.network[3].value, "10.210.0.0/16");
    assert_eq!(reads(&engine), 1, "a change's answer is not read again");
}

#[gpui::test]
fn an_engine_too_old_for_settings_says_so_once_and_offers_no_control(cx: &mut TestAppContext) {
    let (engine, _src, root, c, vcx) = window_on(
        cx,
        "setold",
        &script(&[json!({"on": "engine.settings", "repeat": true,
            "frames": [{"err": {"code": "invalid", "message": "unknown op"}}]})]),
    );
    let old = engine_page(&c, vcx, "the refusal kept", |s| {
        matches!(s, Cards::TooOld { .. })
    });
    assert!(
        matches!(&old, Cards::TooOld { what, .. } if what == "This engine is older than its settings."),
        "{old:?}"
    );
    assert!(vcx.debug_bounds("ct-net-proxy").is_none(), "no control");
    for _ in 0..5 {
        vcx.update(|_, cx| c.update(cx, |v, cx| v.refresh(cx)));
        vcx.run_until_parked();
    }
    assert_eq!(reads(&engine), 1, "asked once, not in a loop");
    let failures = vcx.update(|_, cx| {
        let acts = root.read(cx).acts.read(cx);
        acts.notices.recent().filter(|n| n.bad).count()
    });
    assert_eq!(failures, 0, "no failure is said at the foot for it");
}
