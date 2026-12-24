//! The containers several stacks share, in the window, against the fixture daemons of `--fixture shared`: market, shop
//! and doze's own daemon for the shared ones. That daemon is no stack anywhere; Enter on a shared one opens its page in
//! Containers; no stack's own page sleeps one; and each question's yes asks the one daemon it concerns.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::time::{Duration, Instant};

use doze_control::Verb;
use doze_desk::StackKey;
use doze_desk::act::StackAction;
use doze_desk::shared::SharedAct;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::tests::{over, window_with};
use super::{Root, Screen};
use crate::containers::{ContainersEvent, PageTab, Shown};
use crate::overview::View;
use crate::source::Source;

fn until(
    vcx: &mut VisualTestContext,
    what: &str,
    mut ok: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = Instant::now();
    while !ok(vcx) {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The window once all three daemons have been read.
fn opened(cx: &mut TestAppContext) -> (Source, Entity<Root>, &mut VisualTestContext) {
    let (src, root, vcx) = window_with(cx, "shared", Some("shared"));
    let hub = src.hub.clone();
    until(vcx, "shop and the shared ones", |_| {
        hub.stacks()
            .iter()
            .any(|s| s.name == "shop" && s.link.is_live())
            && hub.sharing().is_some_and(|s| !s.instances.is_empty())
    });
    vcx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
    vcx.update(|_, cx| root.update(cx, |r, cx| r.refresh(cx)));
    vcx.run_until_parked();
    (src, root, vcx)
}

fn go(root: &Entity<Root>, vcx: &mut VisualTestContext, to: Screen) {
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(to, window, cx)));
    vcx.run_until_parked();
}

fn stack(src: &Source, name: &str) -> StackKey {
    src.hub
        .stacks()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap()
        .key
}

/// The page of the shared container `image`, at Overview.
fn page(root: &Entity<Root>, vcx: &mut VisualTestContext, image: &str) {
    go(root, vcx, Screen::Containers);
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.clone();
        c.update(cx, |c, cx| c.open(image, PageTab::Overview, cx));
    });
    vcx.run_until_parked();
}

fn title(root: &Entity<Root>, vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| {
        root.read(cx)
            .dialog()
            .unwrap()
            .read(cx)
            .ask
            .dialog
            .title
            .clone()
    })
}

fn type_in(root: &Entity<Root>, vcx: &mut VisualTestContext, text: &str) {
    vcx.update(|window, cx| {
        let d = root.read(cx).dialog().unwrap();
        d.update(cx, |d, cx| d.type_in(text, window, cx));
    });
    vcx.run_until_parked();
}

#[gpui::test]
fn dozes_own_daemon_is_no_stack_and_its_containers_count_once(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let names: Vec<String> = src.hub.stacks().into_iter().map(|s| s.name).collect();
    assert!(!names.iter().any(|n| n == "shared"), "{names:?}");
    go(&root, vcx, Screen::Library);
    vcx.update(|_, cx| {
        let r = root.read(cx);
        assert!(r.tabs.iter().all(|t| t.name != "shared"));
        let l = r.library.read(cx);
        assert!(l.pulse.cards.iter().all(|c| c.name != "shared"));
        assert_eq!(
            l.pulse.tiles.running.note,
            "shared containers are counted once"
        );
        assert_eq!(
            l.pulse.tiles.containers.shared,
            "2 shared by market and shop"
        );
    });
}

#[gpui::test]
fn opening_a_shared_one_from_its_stack_opens_it_in_containers(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    go(
        &root,
        vcx,
        Screen::Instance(stack(&src, "market"), "postgres".into()),
    );
    vcx.update(|_, cx| {
        let r = root.read(cx);
        assert_eq!(r.screen, Screen::Containers);
        let Shown::Shared(x) = &r.containers.read(cx).shown else {
            panic!("not its page");
        };
        let used: Vec<&str> = x.page.used.iter().map(|u| u.stack.as_str()).collect();
        assert_eq!(
            (x.page.name.as_str(), used),
            ("postgres:18", vec!["market", "shop", "blog"])
        );
        assert_eq!(x.activity.len(), 4, "its wakes, sleeps and parts alone");
    });
    // Esc goes up to the list, on its row.
    vcx.simulate_keystrokes("escape");
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.read(cx);
        assert!(matches!(&c.shown, Shown::List(p) if p.groups[0].title == "Shared"));
        assert_eq!(c.selected.as_deref(), Some("postgres:18"));
    });
}

#[gpui::test]
fn its_page_shows_the_way_to_a_stacks_own_url_and_no_owners(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    page(&root, vcx, "postgres:18");
    let shop = stack(&src, "shop");
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.clone();
        let Shown::Shared(x) = c.read(cx).shown.clone() else {
            panic!("not its page");
        };
        let way = x.page.connect.ways[1].clone();
        assert_eq!((way.key.clone(), way.name.as_str()), (shop.clone(), "db"));
        c.update(cx, |_, cx| {
            cx.emit(ContainersEvent::InStack(way.key, way.name))
        });
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let r = root.read(cx);
        assert_eq!(r.screen, Screen::Stack(shop.clone()));
        let o = r.overview.read(cx);
        assert_eq!(o.view, View::List);
        let pane = o.pane.as_ref().unwrap();
        assert_eq!(pane.name, "db");
        assert!(
            pane.connect.iter().any(|k| k.copy.contains("://shop:")),
            "{:?}",
            pane.connect
        );
    });
}

#[gpui::test]
fn no_stacks_page_sleeps_a_shared_one(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let market = stack(&src, "market");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    for verb in [Verb::Sleep, Verb::Wake, Verb::Restart, Verb::Off] {
        vcx.update(|_, cx| acts.update(cx, |a, cx| a.verb(&market, "postgres", verb, cx)));
        vcx.run_until_parked();
        assert_eq!(over(&root, vcx), "", "{verb:?} asks nothing");
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(src.verbs().is_empty(), "{:?}", src.verbs());
    assert!(src.asked_of_shared().is_empty());
}

#[gpui::test]
fn a_stacks_reset_asks_about_its_own_data_and_goes_to_its_own_daemon(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let market = stack(&src, "market");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.verb(&market, "postgres", Verb::Reset, cx)));
    vcx.run_until_parked();
    assert_eq!(
        title(&root, vcx),
        "reset postgres · this deletes market’s data"
    );
    type_in(&root, vcx, "postgres");
    vcx.simulate_keystrokes("enter");
    until(vcx, "market reset its part", |_| {
        src.verbs() == ["reset postgres"]
    });
    assert!(
        src.asked_of_shared().is_empty(),
        "nobody else's data is asked for"
    );
}

#[gpui::test]
fn sleep_from_its_page_asks_while_it_is_in_use_then_asks_its_daemon(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    page(&root, vcx, "postgres:18");
    vcx.simulate_keystrokes("z");
    vcx.run_until_parked();
    assert_eq!(title(&root, vcx), "sleep postgres:18 · it is in use");
    assert!(src.asked_of_shared().is_empty());
    // Cancel is highlighted; the way to yes is one step.
    vcx.simulate_keystrokes("left enter");
    until(vcx, "its daemon slept it", |_| {
        src.asked_of_shared() == ["sleep postgres-18"]
    });
    assert!(src.verbs().is_empty(), "no stack is asked");
}

#[gpui::test]
fn everybodys_reset_needs_the_name_typed(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    page(&root, vcx, "postgres:18");
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.clone();
        c.update(cx, |c, cx| {
            c.shared_press("postgres:18", SharedAct::Reset, cx)
        });
    });
    vcx.run_until_parked();
    assert_eq!(
        title(&root, vcx),
        "reset postgres:18 · this deletes the data of 3 stacks"
    );
    type_in(&root, vcx, "postgres:18");
    vcx.simulate_keystrokes("enter");
    until(vcx, "its daemon reset it", |_| {
        src.asked_of_shared() == ["reset postgres-18"]
    });
}

#[gpui::test]
fn data_of_a_folder_that_is_gone_goes_for_that_stack_alone(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    page(&root, vcx, "postgres:18");
    vcx.update(|_, cx| {
        let c = root.read(cx).containers.clone();
        let Shown::Shared(x) = c.read(cx).shown.clone() else {
            panic!("not its page");
        };
        let Some(doze_desk::shared::Act::Delete { stack, dir }) = x.page.used[2].act.clone() else {
            panic!("blog's folder is gone");
        };
        assert_eq!(stack, "blog");
        c.update(cx, |c, cx| c.shared_delete("postgres:18", &dir, cx));
    });
    vcx.run_until_parked();
    assert_eq!(over(&root, vcx), "dialog");
    type_in(&root, vcx, "blog");
    vcx.simulate_keystrokes("enter");
    until(vcx, "blog's part went", |_| {
        src.asked_of_shared() == ["share.reset postgres-18 blog"]
    });
}

#[gpui::test]
fn a_restart_that_starts_a_container_empty_asks_first(cx: &mut TestAppContext) {
    let (src, root, vcx) = opened(cx);
    let shop = stack(&src, "shop");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.stack(&shop, StackAction::Restart, cx)));
    until(vcx, "the question", |vcx| over(&root, vcx) == "dialog");
    assert_eq!(title(&root, vcx), "db is now shared · it starts empty");
}
