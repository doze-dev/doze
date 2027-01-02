//! A container's page against the scripted engine on a real socket (the one every client is tested against): its
//! breadcrumb goes back to the list, whole or filtered to its group; Esc and ⌘[ go back with the selection kept on it;
//! and Sleep now, its button and `z`, send `container.sleep` for that container and nothing for one that cannot sleep;
//! a doze stack's container's Sleep now, `z` and Wake go to its stack's daemon, never to the engine, and so do its
//! Turn off, Turn on and switch, where one of the person's own has Stop and Start.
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

#[path = "ct_clean_tests.rs"]
mod clean;
#[path = "ct_files_tests.rs"]
mod files;
#[path = "ct_read_again_tests.rs"]
mod read_again;
#[path = "ct_settings_tests.rs"]
mod settings;

fn line(on: &str, frames: Value) -> String {
    json!({"on": on, "frames": frames, "repeat": true}).to_string()
}

/// A container the market fixture's stack made from its block `block`, awake or asleep.
fn markets(block: &str, phase: &str) -> doze_containers_view::Container {
    serde_json::from_value::<doze_containers_client::control::ContainerView>(json!({
        "id": format!("{:0<64}", hex(block)), "name": format!("market-{block}"), "image": "node:22",
        "image_digest": format!("sha256:{}", "a".repeat(64)), "phase": phase, "created_ms": 0,
        "request": {"labels": {"dev.doze.stack": "market", "dev.doze.block": block, "dev.doze.port": "5173"}},
        "sleep": {"rule": "default"}, "stack": "market", "hostname": format!("{block}.market.doze"),
        "owner": {"kind": "doze-stack", "stack": "market", "block": block},
    }))
    .unwrap()
    .into()
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

/// The made-up machine's day with three of market's own containers: storefront awake, gateway asleep, catalog stopped.
fn with_stacks() -> EngineState {
    let mut day = day();
    day.containers.push(markets("storefront", "running"));
    day.containers.push(markets("gateway", "asleep"));
    day.containers.push(markets("catalog", "exited"));
    day
}

/// Answers what the hub reads with the made-up machine's day, leaves its streams open, and puts a container to sleep.
fn script(state: &EngineState) -> String {
    let done = json!([{"ok": {"done": {}}}]);
    let kare = state.containers.iter().find(|c| c.name == "happy_kare");
    let kare = kare.map(|c| &c.view);
    [
        json!({"hello": {"proto": 1, "version": "0.1.2"}}).to_string(),
        line("engine.status", json!([{"ok": {"engine": state.engine}}])),
        line(
            "container.list",
            json!([{"ok": {"containers": state.containers.iter().map(|c| &c.view).collect::<Vec<_>>()}}]),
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
        line("container.remove", json!([{"ok": {"done": {}}}])),
    ]
    .join("\n")
}

pub(super) struct Engine {
    pub(super) fake: FakeEngine,
    run: PathBuf,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.run);
    }
}

pub(super) fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A window on the market fixture whose containers engine is the scripted one, opened at the Containers tab.
pub(super) fn window<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
) -> (
    Engine,
    Source,
    Entity<Root>,
    Entity<ContainersView>,
    &'a mut VisualTestContext,
) {
    window_on(cx, tag, &script(&with_stacks()))
}

/// [`window`] on an engine that answers as `script` says.
pub(super) fn window_on<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    script: &str,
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
    let fake = FakeEngine::start(&run, script).unwrap();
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

pub(super) fn open(c: &Entity<ContainersView>, name: &str, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open(name, PageTab::Overview, cx)));
    vcx.run_until_parked();
    let shown =
        vcx.update(|_, cx| matches!(&c.read(cx).shown, Shown::Page(p) if p.page.name == name));
    assert!(shown, "{name}'s page");
}

pub(super) fn click(selector: &'static str, vcx: &mut VisualTestContext) {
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
    // By its id: another engine may have one of the same name.
    let names = |name: &str| {
        let day = with_stacks();
        let c = day.containers.iter().find(|c| c.name == name).unwrap();
        format!(r#""container":"{}""#, c.id)
    };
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
        sleeps(&engine)[0].contains(&names("happy_kare")),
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
    assert!(sleeps(&engine)[1].contains(&names("blog-web-1")));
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

/// A stack's container (market's storefront, market's gateway): Sleep now and `z` send the stack's daemon `sleep`
/// for its block, Wake sends it `wake`, as the moon on the stack's own page does; the engine is asked nothing.
#[gpui::test]
fn a_stacks_container_sleeps_and_wakes_through_its_stacks_daemon(cx: &mut TestAppContext) {
    let (engine, src, _root, c, vcx) = window(cx, "stack");
    let verbs = |src: &Source| -> Vec<(String, String)> {
        src.requests()
            .into_iter()
            .filter(|r| matches!(r.op.as_str(), "sleep" | "wake"))
            .map(|r| (r.op, r.db))
            .collect()
    };
    let to_engine = |e: &Engine| -> Vec<String> {
        e.fake
            .seen()
            .into_iter()
            .filter(|l| l.contains("container.sleep") || l.contains("container.start"))
            .collect()
    };
    open(&c, "market-storefront", vcx);
    assert!(
        vcx.debug_bounds("ct-sleep").is_some(),
        "a stack's container offers Sleep now"
    );
    click("ct-sleep", vcx);
    until("the stack's sleep", || !verbs(&src).is_empty());
    assert_eq!(verbs(&src), [("sleep".to_owned(), "storefront".to_owned())]);
    // `z` on the list: the row selected, the same way.
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update(|_, cx| c.update(cx, |v, _| v.selected = Some("market-storefront".into())));
    vcx.simulate_keystrokes("z");
    vcx.run_until_parked();
    until("z's sleep", || verbs(&src).len() == 2);
    // Asleep: Wake, its stack's.
    open(&c, "market-gateway", vcx);
    assert!(vcx.debug_bounds("ct-sleep").is_none());
    click("ct-wake", vcx);
    until("the stack's wake", || verbs(&src).len() == 3);
    assert_eq!(verbs(&src)[2], ("wake".to_owned(), "gateway".to_owned()));
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        to_engine(&engine).is_empty(),
        "asked behind the stack's back: {:?}",
        to_engine(&engine)
    );
}

/// A stack's container (market's storefront, market's catalog): Turn off, where Stop is on one of the person's own,
/// sends the stack's daemon `off` for its block, as does its switch (Space); Turn on, where Start is, sends `on` and
/// then `wake`, as the switch on the stack's own page does. The engine is asked no container.stop or container.start.
/// One of the person's own (happy_kare) keeps Stop, which is the engine's.
#[gpui::test]
fn a_stacks_container_turns_off_and_on_through_its_stacks_daemon(cx: &mut TestAppContext) {
    let (engine, src, _root, c, vcx) = window(cx, "offon");
    let verbs = |src: &Source| -> Vec<(String, String)> {
        src.requests()
            .into_iter()
            .filter(|r| matches!(r.op.as_str(), "off" | "on" | "wake"))
            .map(|r| (r.op, r.db))
            .collect()
    };
    let to_engine = |e: &Engine| -> Vec<String> {
        e.fake
            .seen()
            .into_iter()
            .filter(|l| l.contains("container.stop") || l.contains("container.start"))
            .collect()
    };
    open(&c, "market-storefront", vcx);
    assert!(
        vcx.debug_bounds("ct-stop").is_none(),
        "no Stop on a stack's"
    );
    click("ct-turn-off", vcx);
    until("the stack's off", || !verbs(&src).is_empty());
    assert_eq!(verbs(&src), [("off".to_owned(), "storefront".to_owned())]);
    // Space on the list: its switch, the same way.
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update(|_, cx| c.update(cx, |v, _| v.selected = Some("market-storefront".into())));
    vcx.simulate_keystrokes("space");
    vcx.run_until_parked();
    until("the switch's off", || verbs(&src).len() == 2);
    assert_eq!(verbs(&src)[1], ("off".to_owned(), "storefront".to_owned()));
    // Stopped: Turn on, then its wake.
    open(&c, "market-catalog", vcx);
    assert!(
        vcx.debug_bounds("ct-start").is_none(),
        "no Start on a stack's"
    );
    click("ct-turn-on", vcx);
    until("the stack's on and wake", || verbs(&src).len() == 4);
    assert_eq!(
        verbs(&src)[2..],
        [
            ("on".to_owned(), "catalog".to_owned()),
            ("wake".to_owned(), "catalog".to_owned())
        ]
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        to_engine(&engine).is_empty(),
        "asked behind the stack's back: {:?}",
        to_engine(&engine)
    );
    // One of the person's own: Stop, the engine's, as it was.
    open(&c, "happy_kare", vcx);
    assert!(vcx.debug_bounds("ct-turn-off").is_none());
    assert!(vcx.debug_bounds("ct-stop").is_some());
}
