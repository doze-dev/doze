//! A container's page against the scripted engine on a real socket (the one every client is tested against): its
//! breadcrumb goes back to the list, whole or filtered to its group; Esc and ⌘[ go back with the selection kept on it;
//! and Sleep now, its button and `z`, send `container.sleep` for that container and nothing for one that cannot sleep.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use doze_containers_client::fake::FakeEngine;
use doze_desk::containers::fixtures::day;
use doze_desk::containers::{EngineState, Reach};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::tests::window_from;
use super::{Root, Screen};
use crate::containers::{ContainersView, PageTab, Shown};
use crate::source::Source;

fn line(on: &str, frames: Value) -> String {
    json!({"on": on, "frames": frames, "repeat": true}).to_string()
}

/// Answers what the hub reads with the storyboard's day, leaves its streams open, and puts a container to sleep.
fn script(state: &EngineState) -> String {
    let done = json!([{"ok": {"done": {}}}]);
    let kare = state.containers.iter().find(|c| c.name == "happy_kare");
    [
        json!({"hello": {"proto": 1, "version": "0.1.2"}}).to_string(),
        line("engine.status", json!([{"ok": {"engine": state.engine}}])),
        line(
            "container.list",
            json!([{"ok": {"containers": state.containers}}]),
        ),
        line("image.list", json!([{"ok": {"images": state.images}}])),
        line("volume.list", json!([{"ok": {"volumes": state.volumes}}])),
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
        line("container.sleep", json!([{"ok": {"container": kare}}])),
    ]
    .join("\n")
}

struct Engine {
    fake: FakeEngine,
    run: PathBuf,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.run);
    }
}

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A window on the market fixture whose containers engine is the scripted one, opened at the Containers tab.
fn window<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
) -> (
    Engine,
    Source,
    Entity<Root>,
    Entity<ContainersView>,
    &'a mut VisualTestContext,
) {
    // Short: a Unix socket's path has little room.
    let run = std::env::temp_dir().join(format!("dzp-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&run);
    let fake = FakeEngine::start(&run, &script(&day())).unwrap();
    let engine = doze_desk::EngineSource::Socket(fake.socket().to_owned());
    let src = Source::fixture_on("market", engine).unwrap();
    let hub = src.hub.clone();
    until("the engine connected", || {
        hub.engine().reach == Reach::Connected && !hub.engine().containers.is_empty()
    });
    let (src, root, vcx) = window_from(cx, src);
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    vcx.run_until_parked();
    let c = vcx.update(|_, cx| root.read(cx).containers.clone());
    (Engine { fake, run }, src, root, c, vcx)
}

fn open(c: &Entity<ContainersView>, name: &str, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open(name, PageTab::Overview, cx)));
    vcx.run_until_parked();
    let shown =
        vcx.update(|_, cx| matches!(&c.read(cx).shown, Shown::Page(p) if p.page.name == name));
    assert!(shown, "{name}'s page");
}

fn click(selector: &'static str, vcx: &mut VisualTestContext) {
    let at = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    vcx.simulate_click(at.center(), Modifiers::none());
    vcx.run_until_parked();
}

/// Where the tab is: the page open, the Filter's words, the row selected, and the groups listed.
fn at(
    c: &Entity<ContainersView>,
    vcx: &mut VisualTestContext,
) -> (Option<String>, String, Option<String>, Vec<String>) {
    vcx.update(|_, cx| {
        let v = c.read(cx);
        let groups = match &v.shown {
            Shown::List(p) => p.groups.iter().map(|g| g.title.clone()).collect(),
            _ => Vec::new(),
        };
        (v.open.clone(), v.query.clone(), v.selected.clone(), groups)
    })
}

#[gpui::test]
fn the_breadcrumb_goes_back_to_the_list_whole_or_filtered_to_its_group(cx: &mut TestAppContext) {
    let (_engine, _src, _root, c, vcx) = window(cx, "crumbs");
    open(&c, "blog-web-1", vcx);
    let group = vcx.update(|_, cx| match &c.read(cx).shown {
        Shown::Page(p) => p.group.clone(),
        _ => String::new(),
    });
    assert_eq!(group, "blog");
    click("ct-crumb-group", vcx);
    assert_eq!(
        at(&c, vcx),
        (
            None,
            "blog".to_owned(),
            Some("blog-web-1".to_owned()),
            vec!["blog".to_owned()]
        ),
        "the list filtered to its group, the container still selected"
    );
    open(&c, "happy_kare", vcx);
    click("ct-crumb-list", vcx);
    let (page, query, selected, groups) = at(&c, vcx);
    assert_eq!((page, query.as_str()), (None, ""), "the whole list");
    assert_eq!(selected.as_deref(), Some("happy_kare"));
    assert_eq!(groups, ["blog", "market", "On their own"]);
}

#[gpui::test]
fn esc_and_cmd_bracket_go_back_to_the_list_with_the_selection_kept(cx: &mut TestAppContext) {
    let (_engine, _src, root, c, vcx) = window(cx, "back");
    for keys in ["escape", "cmd-["] {
        open(&c, "happy_kare", vcx);
        vcx.simulate_keystrokes(keys);
        vcx.run_until_parked();
        let (page, _, selected, _) = at(&c, vcx);
        assert_eq!(
            (page, selected.as_deref()),
            (None, Some("happy_kare")),
            "{keys} goes back to the list, the row kept"
        );
        let screen = vcx.update(|_, cx| root.read(cx).screen.clone());
        assert_eq!(screen, Screen::Containers, "{keys} left the tab");
    }
    // On the list, ⌘[ is the window's own way back.
    vcx.simulate_keystrokes("cmd-[");
    vcx.run_until_parked();
    let screen = vcx.update(|_, cx| root.read(cx).screen.clone());
    assert_ne!(screen, Screen::Containers, "⌘[ on the list steps back");
}

#[gpui::test]
fn sleep_now_sends_container_sleep_for_that_container_and_nothing_for_one_asleep(
    cx: &mut TestAppContext,
) {
    let (engine, _src, _root, c, vcx) = window(cx, "sleep");
    let sleeps = |e: &Engine| -> Vec<String> {
        e.fake
            .seen()
            .into_iter()
            .filter(|l| l.contains(r#""op":"container.sleep""#))
            .collect()
    };
    open(&c, "happy_kare", vcx);
    click("ct-sleep", vcx);
    until("the button's sleep", || !sleeps(&engine).is_empty());
    assert!(
        sleeps(&engine)[0].contains(r#""container":"happy_kare""#),
        "{:?}",
        sleeps(&engine)
    );
    // `z` on the list: the row selected.
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update(|_, cx| c.update(cx, |v, _| v.selected = Some("blog-web-1".into())));
    vcx.simulate_keystrokes("z");
    vcx.run_until_parked();
    until("z's sleep", || sleeps(&engine).len() == 2);
    assert!(sleeps(&engine)[1].contains(r#""container":"blog-web-1""#));
    // A sleeping one has no Sleep now: `z` sends nothing, and its page offers Wake.
    vcx.update(|_, cx| c.update(cx, |v, _| v.selected = Some("blog-db-1".into())));
    vcx.simulate_keystrokes("z");
    vcx.run_until_parked();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(sleeps(&engine).len(), 2, "z slept a sleeping container");
    open(&c, "blog-db-1", vcx);
    assert!(
        vcx.debug_bounds("ct-sleep").is_none(),
        "Sleep now on a sleeping container"
    );
    assert!(vcx.debug_bounds("ct-wake").is_some());
}
