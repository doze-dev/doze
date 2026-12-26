//! Favourites in the window: ⌘D and the star on a stack and on a service with a page, what cannot be starred, a sixth
//! waiting in Settings for a place, and ⌘K's rows.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use doze_desk::favourites::{Favourite, MOST};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::tests::window;
use super::{Root, Screen};
use crate::favourites::{list, palette_rows, waiting};
use crate::source::Source;

fn go(root: &Entity<Root>, vcx: &mut VisualTestContext, to: Screen) {
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(to, window, cx)));
    vcx.run_until_parked();
}

fn names(src: &Source, vcx: &mut VisualTestContext) -> Vec<String> {
    let stacks = src.hub.stacks();
    vcx.update(|_, cx| list(cx).iter().map(|f| f.name(&stacks)).collect())
}

fn said(vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| {
        let acts = crate::act::acts(cx).unwrap();
        let last = acts.read(cx).notices.recent().next();
        last.map(|n| n.text.clone()).unwrap_or_default()
    })
}

/// Clicks what is drawn under the debug name `what`.
fn click(vcx: &mut VisualTestContext, what: &'static str) {
    let at = vcx.debug_bounds(what).unwrap().center();
    vcx.simulate_click(at, gpui::Modifiers::default());
    vcx.run_until_parked();
}

#[gpui::test]
fn the_star_and_its_key_star_a_stack_and_a_page_and_take_them_away(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    let shop = src.first.clone().unwrap();
    vcx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
    go(&root, vcx, Screen::Stack(shop.clone()));
    vcx.simulate_keystrokes("cmd-d");
    assert_eq!(names(&src, vcx), ["shop"]);
    go(&root, vcx, Screen::Instance(shop.clone(), "api".into()));
    click(vcx, "star");
    assert_eq!(names(&src, vcx), ["shop", "shop api"]);
    // A database opens nothing in a browser: no star, and the key says why.
    go(&root, vcx, Screen::Instance(shop.clone(), "db".into()));
    assert!(vcx.debug_bounds("star").is_none());
    vcx.simulate_keystrokes("cmd-d");
    assert_eq!(names(&src, vcx).len(), 2);
    assert!(
        said(vcx).starts_with("db has no page to open"),
        "{}",
        said(vcx)
    );
    go(&root, vcx, Screen::Stack(shop));
    click(vcx, "star-on");
    assert_eq!(names(&src, vcx), ["shop api"]);
    go(&root, vcx, Screen::Library);
    vcx.simulate_keystrokes("cmd-d");
    assert!(said(vcx).starts_with("Open a stack"), "{}", said(vcx));
}

#[gpui::test]
fn a_sixth_waits_in_settings_until_one_is_taken_away(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    let shop = src.first.clone().unwrap();
    vcx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(900.)));
    vcx.update(|_, cx| {
        for i in 0..MOST {
            let f = Favourite {
                key: format!("/gone/{i}"),
                stack: format!("gone{i}"),
                service: String::new(),
            };
            crate::favourites::add(&f, cx);
        }
    });
    let waits = |vcx: &mut VisualTestContext| vcx.update(|_, cx| waiting(cx).is_some());
    go(&root, vcx, Screen::Stack(shop.clone()));
    vcx.simulate_keystrokes("cmd-d");
    vcx.run_until_parked();
    assert!(waits(vcx));
    assert_eq!(names(&src, vcx).len(), MOST, "none was dropped");
    vcx.update(|_, cx| assert_eq!(root.read(cx).screen, Screen::Settings));
    // Leaving Settings without choosing gives it up.
    go(&root, vcx, Screen::Stack(shop.clone()));
    assert!(!waits(vcx));
    vcx.simulate_keystrokes("cmd-d");
    vcx.run_until_parked();
    click(vcx, "favourite-remove-1");
    assert_eq!(
        names(&src, vcx),
        ["gone0", "gone2", "gone3", "gone4", "shop"]
    );
    assert!(!waits(vcx));
}

#[gpui::test]
fn the_palette_names_what_it_stars_and_says_the_same_twice_without_harm(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    let shop = src.first.clone().unwrap();
    let key = shop.dir().to_string_lossy().into_owned();
    let stacks = src.hub.stacks();
    let labels = |vcx: &mut VisualTestContext| -> Vec<String> {
        vcx.update(|_, cx| {
            palette_rows(&stacks, (&key, "api"), cx)
                .into_iter()
                .map(|r| r.label)
                .collect()
        })
    };
    assert_eq!(
        labels(vcx),
        ["Add shop api to favourites", "Add shop to favourites"]
    );
    let add = vcx.update(|_, cx| palette_rows(&stacks, (&key, "api"), cx)[0].doing.clone());
    for _ in 0..2 {
        vcx.update(|window, cx| root.update(cx, |r, cx| r.run_doing(&add, window, cx)));
        assert_eq!(names(&src, vcx), ["shop api"]);
    }
    assert_eq!(
        labels(vcx),
        ["Add shop to favourites", "Remove shop api from favourites"]
    );
    let away = vcx.update(|_, cx| palette_rows(&stacks, ("", ""), cx)[0].doing.clone());
    for _ in 0..2 {
        vcx.update(|window, cx| root.update(cx, |r, cx| r.run_doing(&away, window, cx)));
        assert!(names(&src, vcx).is_empty());
    }
}
