//! The Images page's clean-up against the scripted engine on a real socket (owner's report: "Remove 2 images" did
//! nothing). Its button says "Removing…" while the engine works, the foot says what went, and the page shows the
//! images read again with the card gone; a refusal says why and leaves the card; Needs you's "Clean up" does the
//! same; and nothing wakes the engine's sleeping VM for it.

use std::time::{Duration, Instant};

use doze_desk::containers::Pane;
use doze_desk::containers::fixtures::{day, evening};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::super::Root;
use super::{click, window_on};
use crate::containers::{ContainersView, Shown};

fn gone(dry: bool) -> Value {
    let image = |n: char, name: &str| json!({"digest": format!("sha256:{}", n.to_string().repeat(64)), "references": [name], "bytes": 169u64 << 20});
    json!({"reclaimed": {"dry_run": dry, "bytes": 338u64 << 20,
        "images": [image('1', "old/a:1"), image('2', "old/b:1")]}})
}

/// The engine asleep with the day's images, two used by nothing; `real` answers the clean-up; once asked, the
/// lists read again are empty.
fn script(real: &Value) -> String {
    let line = |on: &str, when: Value, frames: Value, repeat: bool| {
        json!({"on": on, "when": when, "frames": frames, "repeat": repeat}).to_string()
    };
    let done = json!([{"ok": {"done": {}}}]);
    let disk = json!({"images_bytes": 1, "containers_bytes": 0, "volumes_bytes": 0, "build_cache_bytes": 0,
        "logs_bytes": 0, "reclaimable_bytes": 0});
    let nothing = json!({"reclaimed": {"dry_run": true, "images": [], "bytes": 0}});
    [
        json!({"hello": {"proto": 1, "version": "0.1.5"}}).to_string(),
        line(
            "engine.status",
            json!({}),
            json!([{"ok": {"engine": evening().engine}}]),
            true,
        ),
        line(
            "container.list",
            json!({}),
            json!([{"ok": {"containers": day().containers}}]),
            true,
        ),
        line(
            "image.list",
            json!({}),
            json!([{"ok": {"images": day().images}}]),
            false,
        ),
        line(
            "image.list",
            json!({}),
            json!([{"ok": {"images": []}}]),
            true,
        ),
        line(
            "volume.list",
            json!({}),
            json!([{"ok": {"volumes": []}}]),
            true,
        ),
        line(
            "disk.usage",
            json!({}),
            json!([{"ok": {"disk": disk}}]),
            true,
        ),
        line(
            "disk.reclaim",
            json!({"dry_run": true}),
            json!([{"ok": gone(true)}]),
            false,
        ),
        line(
            "disk.reclaim",
            json!({"dry_run": true}),
            json!([{"ok": nothing}]),
            true,
        ),
        line(
            "disk.reclaim",
            json!({"dry_run": null}),
            json!([real]),
            false,
        ),
        line("events", json!({}), done.clone(), true),
        line("stats", json!({}), done, true),
    ]
    .join("\n")
}

/// What the foot said, each with whether it was marked as a failure.
fn said(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Vec<(String, bool)> {
    vcx.update(|_, cx| {
        root.read(cx)
            .acts
            .read(cx)
            .notices
            .recent()
            .map(|n| (n.text.clone(), n.bad))
            .collect()
    })
}

/// The card's button word, or `None` when there is no card.
fn card(c: &Entity<ContainersView>, vcx: &mut VisualTestContext) -> Option<String> {
    vcx.update(|_, cx| match &c.read(cx).shown {
        Shown::Images(p) => p.clean.as_ref().map(|k| k.label.clone()),
        _ => panic!("not the Images page"),
    })
}

/// Until the foot says `words` (`bad`: marked as a failure), letting the app run.
fn until_said(root: &Entity<Root>, words: &str, bad: bool, vcx: &mut VisualTestContext) {
    let start = Instant::now();
    while !said(root, vcx).iter().any(|(s, b)| s == words && *b == bad) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "never said {words:?}: {:?}",
            said(root, vcx)
        );
        std::thread::sleep(Duration::from_millis(10));
        vcx.run_until_parked();
    }
}

fn images(c: &Entity<ContainersView>, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| c.update(cx, |v, cx| v.show(Pane::Images, cx)));
    vcx.run_until_parked();
}

#[gpui::test]
fn remove_two_images_says_removing_then_what_went_and_the_card_goes(cx: &mut TestAppContext) {
    let (engine, _src, root, c, vcx) = window_on(cx, "clean", &script(&json!({"ok": gone(false)})));
    images(&c, vcx);
    // Opening the tab hints the engine awake (`Hub::engine_hint`); the clean-up itself asks for no wake.
    let wakes = |e: &super::Engine| e.fake.ops().iter().filter(|o| *o == "engine.wake").count();
    let hinted = wakes(&engine);
    assert_eq!(card(&c, vcx).as_deref(), Some("Remove 2 images"));
    // The click's own frame: the button says it is at work before the engine answers.
    let busy = vcx.update(|_, cx| {
        c.update(cx, |v, cx| {
            v.clean(cx);
            v.clean(cx); // a second click asks nothing more
            match &v.shown {
                Shown::Images(p) => p.clean.as_ref().map(|k| (k.label.clone(), k.busy)),
                _ => None,
            }
        })
    });
    assert_eq!(busy, Some(("Removing…".to_owned(), true)));
    until_said(&root, "Removed 2 images, 338 MB", false, vcx);
    assert_eq!(
        card(&c, vcx),
        None,
        "the images were read again: the card went"
    );
    let rows = vcx.update(|_, cx| match &c.read(cx).shown {
        Shown::Images(p) => p.rows.len(),
        _ => usize::MAX,
    });
    assert_eq!(rows, 0);
    let ops = engine.fake.ops();
    assert_eq!(
        ops.iter().filter(|o| *o == "disk.reclaim").count(),
        3,
        "the first dry run, one clean-up, the dry run read after it: {ops:?}"
    );
    assert_eq!(wakes(&engine), hinted, "{ops:?}");
}

#[gpui::test]
fn the_cards_button_is_what_a_click_reaches(cx: &mut TestAppContext) {
    let (_engine, _src, root, c, vcx) =
        window_on(cx, "cleanclick", &script(&json!({"ok": gone(false)})));
    images(&c, vcx);
    click("ct-clean", vcx);
    until_said(&root, "Removed 2 images, 338 MB", false, vcx);
    assert_eq!(card(&c, vcx), None);
}

#[gpui::test]
fn a_refused_clean_up_says_why_and_keeps_the_card(cx: &mut TestAppContext) {
    let refused = json!({"err": {"code": "internal", "message": "the blob store is read-only"}});
    let (_engine, _src, root, c, vcx) = window_on(cx, "cleanno", &script(&refused));
    images(&c, vcx);
    click("ct-clean", vcx);
    until_said(
        &root,
        "Nothing was removed: the blob store is read-only",
        true,
        vcx,
    );
    assert_eq!(
        card(&c, vcx).as_deref(),
        Some("Remove 2 images"),
        "ready to try again"
    );
}

#[gpui::test]
fn needs_yous_clean_up_is_the_same_clean_up(cx: &mut TestAppContext) {
    let (_engine, _src, root, c, vcx) =
        window_on(cx, "cleanneeds", &script(&json!({"ok": gone(false)})));
    images(&c, vcx);
    vcx.update(|_, cx| root.update(cx, |r, cx| r.engine_ask("clean", "", cx)));
    until_said(&root, "Removed 2 images, 338 MB", false, vcx);
    assert_eq!(card(&c, vcx), None);
}
