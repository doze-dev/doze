//! The window wired end to end, in a gpui test window over a fixture daemon (a throwaway home, never the real one):
//! ⌘K's verbs reach acting and ask where Go asks, Needs you's fixes run, and the Library's space looks before Up.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Root, Screen};
use crate::actions::{OpenBell, OpenPalette};
use crate::overlays::Overlay;
use crate::source::Source;

fn boot(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        let _ = crate::theme::apply(
            cx,
            crate::theme::Choice::default(),
            gpui::WindowAppearance::Dark,
        );
        let keys = crate::actions::keymap(cx);
        cx.bind_keys(keys);
    });
}

/// A window on the fixture `name`, once the hub has its stack live and the acme stack beside it.
pub(super) fn window<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (Source, Entity<Root>, &'a mut VisualTestContext) {
    window_with(cx, name, None)
}

/// [`window`], with the containers engine in the desk fixture `engine`.
pub(super) fn window_with<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    engine: Option<&str>,
) -> (Source, Entity<Root>, &'a mut VisualTestContext) {
    window_from(cx, Source::fixture(name, None, engine).unwrap())
}

/// A window on the source `src` (a fixture's), once the hub has its stack live and the acme stack beside it.
pub(super) fn window_from(
    cx: &mut TestAppContext,
    src: Source,
) -> (Source, Entity<Root>, &mut VisualTestContext) {
    boot(cx);
    src.hub.set_visible(true);
    // A home where no stack is up has none to wait for.
    let up = |key: &doze_desk::StackKey| src.hub.stack(key).is_some_and(|s| s.link.is_live());
    let start = Instant::now();
    while !src.first.as_ref().is_none_or(up) || !src.hub.stacks().iter().any(|s| s.name == "acme") {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:?}: no stack",
            src.first
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let (hub, first, facts) = (src.hub.clone(), src.first.clone(), src.facts.clone());
    let (root, vcx) = cx.add_window_view(|window, cx| Root::new(hub, first, facts, window, cx));
    vcx.update(|_, cx| root.update(cx, |r, cx| r.refresh(cx)));
    vcx.run_until_parked();
    (src, root, vcx)
}

/// Waits for the window's stack to settle ([`Source::settled`]: metered, its scripts played, the hub's clock held),
/// then has the window read it again, as the app's next batch would (a test has none): what came after the window's
/// first read, and the wakes that follow from it (the daemon going quiet), are the page's before the test's time moves.
pub(super) fn settle(src: &Source, root: &Entity<Root>, vcx: &mut VisualTestContext) {
    assert!(src.settled(), "the fixture stack never settled");
    vcx.update(|_, cx| root.update(cx, |r, cx| r.keep_time(cx)));
    vcx.run_until_parked();
}

/// What is open over the page.
pub(super) fn over(root: &Entity<Root>, vcx: &mut VisualTestContext) -> &'static str {
    vcx.update(|_, cx| match &root.read(cx).overlay {
        Some(Overlay::Palette(_)) => "palette",
        Some(Overlay::Help(_)) => "help",
        Some(Overlay::Dialog(_)) => "dialog",
        Some(Overlay::Form(_)) => "form",
        Some(Overlay::Preflight(_)) => "preflight",
        Some(Overlay::Start(_)) => "start",
        Some(Overlay::Bell(_)) => "bell",
        Some(Overlay::Admin(_)) => "admin",
        None => "",
    })
}

/// Waits (the daemon answers a verb after 700 ms) until the daemon was asked `verb`.
fn asked(src: &Source, vcx: &mut VisualTestContext, verb: &str) {
    let start = Instant::now();
    while !src.verbs().iter().any(|v| v == verb) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "never asked {verb}: {:?}",
            src.verbs()
        );
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(super) fn palette(root: &Entity<Root>, vcx: &mut VisualTestContext, words: &str) {
    vcx.update(|window, cx| root.update(cx, |r, cx| r.on_palette(&OpenPalette, window, cx)));
    vcx.run_until_parked();
    vcx.simulate_input(words);
    vcx.run_until_parked();
}

#[gpui::test]
fn palette_sleep_db_asks_as_go_does_and_yes_reaches_the_daemon(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    palette(&root, vcx, "sleep db");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(over(&root, vcx), "dialog");
    let d = vcx.update(|_, cx| root.read(cx).dialog().unwrap().read(cx).ask.dialog.clone());
    // Go's sleep dialog for db, which api uses: sleep both (highlighted), db only, turn it off, or cancel.
    assert_eq!((d.kind.as_str(), d.title.as_str()), ("sleep", "Sleep db?"));
    let labels: Vec<&str> = d.buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Sleep db and api", "Sleep db only", "Turn db off", "Cancel"]
    );
    assert!(d.needed && d.default == 0);
    assert!(src.verbs().is_empty());
    vcx.simulate_keystrokes("enter");
    asked(&src, vcx, "sleep api");
    asked(&src, vcx, "sleep db");
    assert_eq!(over(&root, vcx), "");
}

#[gpui::test]
fn palette_sleep_cache_goes_straight_as_go_does(cx: &mut TestAppContext) {
    // Go's row says "⏎ sleep now": nothing uses cache, so nothing is asked.
    let (src, root, vcx) = window(cx, "shop");
    palette(&root, vcx, "sleep ca");
    vcx.simulate_keystrokes("enter");
    asked(&src, vcx, "sleep cache");
    assert_eq!(over(&root, vcx), "");
}

#[gpui::test]
fn palette_cmd_enter_on_a_crashing_service_restarts_it(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "crash");
    palette(&root, vcx, "api");
    vcx.simulate_keystrokes("cmd-enter");
    asked(&src, vcx, "restart api");
}

#[gpui::test]
fn needs_you_restart_on_a_crashing_api_restarts_it(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "crash");
    let start = Instant::now();
    let at = loop {
        let at = vcx.update(|_, cx| {
            root.read(cx)
                .attn
                .list
                .items
                .iter()
                .position(|i| i.instance == "api")
        });
        if let Some(at) = at {
            break at;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "api never needed you"
        );
        vcx.update(|_, cx| root.update(cx, |r, cx| r.rebuild_attention(cx)));
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    };
    let fix = vcx.update(|_, cx| root.read(cx).attn.list.items[at].fixes[0].label.clone());
    assert_eq!(fix, "Restart");
    vcx.update(|window, cx| window.dispatch_action(Box::new(OpenBell), cx));
    vcx.run_until_parked();
    assert_eq!(over(&root, vcx), "bell");
    for _ in 0..at {
        vcx.simulate_keystrokes("down");
    }
    vcx.simulate_keystrokes("enter");
    asked(&src, vcx, "restart api");
}

#[gpui::test]
fn up_on_a_stopped_stack_looks_before_it_runs(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    // acme starts api on 3000: something else holds it (this test, or whatever already does), so the checks stop.
    let _held = std::net::TcpListener::bind(("127.0.0.1", 3000)).ok();
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
    vcx.run_until_parked();
    let acme = vcx.update(|_, cx| {
        let l = root.read(cx).library.read(cx);
        l.lib
            .stacks
            .iter()
            .find(|s| s.name == "acme")
            .unwrap()
            .key
            .clone()
    });
    // Home has no switch (direction A): Up is asked as ⌘K and the stack's page ask it.
    vcx.update(|_, cx| {
        let l = root.read(cx).library.clone();
        l.update(cx, |l, cx| {
            l.act(&acme, doze_desk::act::StackAction::UpLast, cx)
        });
    });
    let start = Instant::now();
    while over(&root, vcx) != "preflight" {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no checks before Up"
        );
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    let blocked = vcx.update(|_, cx| match &root.read(cx).overlay {
        Some(Overlay::Preflight(p)) => p.read(cx).check.found.blocked,
        _ => false,
    });
    assert!(blocked);
    // ⏎ leaves everything as it is: of what the sheet offers, one ends a program that doze did not start.
    let ran = src.verbs().len();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!((over(&root, vcx), src.verbs().len()), ("", ran));
}

/// acme's key, and Up on it run straight (the checks aside), until the fixture's stand-in doze has failed it.
fn failed_up(
    src: &Source,
    root: &Entity<Root>,
    vcx: &mut VisualTestContext,
) -> doze_desk::StackKey {
    let acme = src
        .hub
        .stacks()
        .into_iter()
        .find(|s| s.name == "acme")
        .unwrap()
        .key;
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    let k = acme.clone();
    vcx.update(|_, cx| {
        acts.update(cx, |a, cx| {
            a.run_stack(&k, doze_desk::act::StackAction::UpLast, cx);
        });
    });
    let toasts = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            acts.read(cx)
                .notices
                .toasts()
                .iter()
                .map(|t| t.notice.text.clone())
                .collect::<Vec<_>>()
        })
    };
    assert!(toasts(vcx).iter().any(|t| t.contains("bringing acme up")));
    let start = Instant::now();
    while vcx.update(|_, cx| !acts.read(cx).failed.contains_key(&acme)) {
        assert!(start.elapsed() < Duration::from_secs(15), "Up never failed");
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    // The toast that said it was under way stays as an ordinary toast (Go `s.Say`); the failure adds none: it is the
    // banner's and Needs you's.
    assert_eq!(toasts(vcx), ["bringing acme up as last time…"]);
    acme
}

/// Waits until Needs you holds acme's failure.
fn failure_listed(root: &Entity<Root>, vcx: &mut VisualTestContext) {
    let start = Instant::now();
    while !vcx.update(|_, cx| {
        root.read(cx)
            .attn
            .list
            .items
            .iter()
            .any(|i| i.kind == "failed")
    }) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no failure in Needs you"
        );
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    vcx.run_until_parked();
}

#[gpui::test]
fn a_failed_up_on_its_page_is_the_banner_alone(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    let acme = src
        .hub
        .stacks()
        .into_iter()
        .find(|s| s.name == "acme")
        .unwrap()
        .key;
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Stack(acme), window, cx)));
    vcx.run_until_parked();
    failed_up(&src, &root, vcx);
    failure_listed(&root, vcx);
    let alerts = vcx.update(|_, cx| root.read(cx).attn.alerts.len());
    assert_eq!(alerts, 0, "the page's banner says it; no alert over it");
}

#[gpui::test]
fn a_failed_up_elsewhere_alerts(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.go_door(doze_desk::containers::doors::Door::Containers, window, cx);
        });
    });
    vcx.run_until_parked();
    failed_up(&src, &root, vcx);
    failure_listed(&root, vcx);
    let kinds: Vec<&str> =
        vcx.update(|_, cx| root.read(cx).attn.alerts.iter().map(|a| a.kind).collect());
    assert_eq!(kinds, ["failed"]);
}

/// On Home, Needs you leads with the failure: no alert over it.
#[gpui::test]
fn a_failed_up_on_home_does_not_alert(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
    vcx.run_until_parked();
    failed_up(&src, &root, vcx);
    failure_listed(&root, vcx);
    let alerts = vcx.update(|_, cx| root.read(cx).attn.alerts.len());
    assert_eq!(alerts, 0);
}

/// The stack's page, at a size that draws its head and toolbar whole.
fn stack_page(src: &Source, root: &Entity<Root>, vcx: &mut VisualTestContext) {
    let key = src.first.clone().unwrap();
    vcx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.refresh(cx);
            r.go(Screen::Stack(key), window, cx);
        });
    });
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
}

/// Presses the control drawn as `selector`.
fn press(selector: &'static str, vcx: &mut VisualTestContext) {
    let at = vcx.debug_bounds(selector).unwrap();
    vcx.simulate_click(at.center(), gpui::Modifiers::none());
    vcx.run_until_parked();
}

/// Sleep all is a button over the services' switches, beside the head's one switch (Up): one press asks the daemon to
/// put every service to sleep (`sleep` with no name), and nothing else.
#[gpui::test]
fn the_sleep_all_button_puts_every_service_to_sleep(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    stack_page(&src, &root, vcx);
    assert!(
        vcx.debug_bounds("stack-switch").is_some(),
        "the head's Up switch"
    );
    assert!(src.verbs().is_empty());
    press("sleep-all", vcx);
    asked(&src, vcx, "sleep ");
    assert_eq!(src.verbs(), ["sleep "], "one sleep, for the whole stack");
}

/// With every service asleep the same button is Wake all: one press asks the daemon to wake every service (`wake`
/// with no name).
#[gpui::test]
fn the_wake_all_button_wakes_every_service(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop-asleep");
    stack_page(&src, &root, vcx);
    assert!(vcx.update(|_, cx| root.read(cx).overview.read(cx).home.asleep));
    press("sleep-all", vcx);
    asked(&src, vcx, "wake ");
    assert_eq!(src.verbs(), ["wake "], "one wake, for the whole stack");
}
