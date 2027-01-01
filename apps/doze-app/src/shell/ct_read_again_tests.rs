//! The engine's connection goes and comes back, against the scripted engine on a real socket. With another engine there,
//! whose containers have the same names, nothing asked about the first one's reaches it; the same engine back keeps the
//! page, the bar and the ask as they were.

use std::time::Duration;

use doze_desk::containers::last_word::READ_AGAIN;
use doze_desk::containers::{Ask, Reach, sheets};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use super::super::Root;
use super::{Engine, line, open, until, window, with_stacks};
use crate::containers::{ContainersView, PageTab};
use crate::source::Source;

/// Well past the Undo bar's time.
const PAST_UNDO: Duration = Duration::from_secs(60);

/// The day's containers in another engine: the same names, other ids.
fn others() -> String {
    let held: Vec<_> = with_stacks()
        .containers
        .iter()
        .map(|c| {
            let mut v = c.view.clone();
            v.id = v.id.chars().rev().collect();
            v
        })
        .collect();
    line("container.list", json!([{"ok": {"containers": held}}]))
}

/// The connection ends, and an engine answers again: read, and on the page.
fn comes_back(
    engine: &Engine,
    src: &Source,
    (root, c): (&Entity<Root>, &Entity<ContainersView>),
    vcx: &mut VisualTestContext,
) {
    let before = src.hub.engine().readings;
    engine.fake.hang_up();
    until("read again", || {
        let e = src.hub.engine();
        e.readings > before && e.reach == Reach::Connected
    });
    vcx.update(|_, cx| c.update(cx, |v, cx| v.refresh(cx)));
    vcx.update(|_, cx| root.update(cx, |r, cx| r.refresh(cx)));
    vcx.run_until_parked();
}

fn asked(e: &Engine, op: &str) -> Vec<String> {
    let op = format!(r#""op":"{op}""#);
    let seen = e.fake.seen();
    seen.into_iter().filter(|l| l.contains(&op)).collect()
}

fn said(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Vec<String> {
    vcx.update(|_, cx| {
        let acts = root.read(cx).acts.read(cx);
        acts.notices.recent().map(|n| n.text.clone()).collect()
    })
}

fn id(src: &Source, name: &str) -> String {
    let e = src.hub.engine();
    let c = e.containers.iter().find(|c| c.name == name).unwrap();
    c.id.clone()
}

#[gpui::test]
fn what_was_asked_of_one_engine_never_reaches_another(cx: &mut TestAppContext) {
    let (engine, src, root, c, vcx) = window(cx, "other");
    open(&c, "blog-web-1", vcx);
    vcx.update(|_, cx| c.update(cx, |v, cx| v.remove_later(vec!["happy_kare".into()], cx)));
    open(&c, "blog-web-1", vcx);
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            let d = sheets::sleep_engine(&src.hub.engine(), Vec::new()).unwrap();
            r.containers_dialog(d, window, cx);
        });
    });
    vcx.run_until_parked();

    engine.fake.answer(&others()).unwrap();
    comes_back(&engine, &src, (&root, &c), vcx);
    let (page, bar) = vcx.update(|_, cx| (c.read(cx).open.clone(), c.read(cx).pending.is_some()));
    assert_eq!((page, bar), (None, false), "its page and its bar went");

    // The yes to the question from before.
    vcx.update(|_, cx| {
        let d = root.read(cx).dialog().unwrap().clone();
        d.update(cx, |d, cx| {
            let yes = d
                .ask
                .dialog
                .buttons
                .iter()
                .find(|b| b.verb == sheets::VERB_SLEEP);
            let yes = yes.unwrap().clone();
            cx.emit(crate::overlays::dialog::DialogEvent::Chose(
                yes,
                String::new(),
            ));
        });
    });
    vcx.run_until_parked();
    vcx.executor().advance_clock(PAST_UNDO);
    vcx.run_until_parked();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(asked(&engine, "container.remove"), Vec::<String>::new());
    assert_eq!(asked(&engine, "engine.stop"), Vec::<String>::new());
    let said = said(&root, vcx);
    assert!(said.iter().any(|s| s == READ_AGAIN), "{said:?}");
}

#[gpui::test]
fn the_same_engine_back_keeps_the_page_and_the_bar(cx: &mut TestAppContext) {
    let (engine, src, root, c, vcx) = window(cx, "same");
    vcx.update(|_, cx| c.update(cx, |v, cx| v.remove_later(vec!["happy_kare".into()], cx)));
    open(&c, "blog-web-1", vcx);
    comes_back(&engine, &src, (&root, &c), vcx);
    let (page, bar) = vcx.update(|_, cx| (c.read(cx).open.clone(), c.read(cx).pending.is_some()));
    assert_eq!((page.as_deref(), bar), (Some("blog-web-1"), true));
    vcx.executor().advance_clock(PAST_UNDO);
    vcx.run_until_parked();
    until("the remove", || {
        !asked(&engine, "container.remove").is_empty()
    });
    let sent = asked(&engine, "container.remove").join("\n");
    assert!(sent.contains(&id(&src, "happy_kare")), "{sent}");
}

/// ⌘K's rows name what the engine held as it opened.
#[gpui::test]
fn a_row_of_the_palette_from_before_is_not_done(cx: &mut TestAppContext) {
    let (engine, src, root, c, vcx) = window(cx, "row");
    super::super::tests::palette(&root, vcx, "stop happy_kare");
    engine.fake.answer(&others()).unwrap();
    comes_back(&engine, &src, (&root, &c), vcx);
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    let said = said(&root, vcx);
    assert!(said.iter().any(|s| s == READ_AGAIN), "{said:?}");
    assert_eq!(asked(&engine, "container.stop"), Vec::<String>::new());
}

/// What is pressed on a page from before the reading names the container it shows, which another engine does not have.
#[gpui::test]
fn a_press_before_the_reading_names_the_container_on_the_page(cx: &mut TestAppContext) {
    let (engine, src, _root, c, vcx) = window(cx, "press");
    let was = id(&src, "happy_kare");
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open("happy_kare", PageTab::Files, cx)));
    vcx.run_until_parked();
    engine.fake.answer(&others()).unwrap();
    engine.fake.hang_up();
    until("another engine is read", || id(&src, "happy_kare") != was);
    // The page has not looked yet.
    vcx.update(|_, cx| c.update(cx, |v, cx| v.files_go("/etc", false, cx)));
    vcx.run_until_parked();
    vcx.update(|_, cx| c.update(cx, |v, cx| v.ask(Ask::Stop, "happy_kare", false, cx)));
    vcx.run_until_parked();
    until("the stop", || !asked(&engine, "container.stop").is_empty());
    let sent = asked(&engine, "container.stop").join("\n");
    assert!(sent.contains(&was), "{sent}");
    let etc = || {
        let all = engine.fake.seen().into_iter();
        all.filter(|l| l.contains(r#""/etc""#)).collect::<Vec<_>>()
    };
    until("the files", || !etc().is_empty());
    assert!(etc().join("\n").contains(&was), "{:?}", etc());
}
