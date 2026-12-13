//! Home (direction A) in a gpui test window over the market fixture: the arrow keys walk the stack cards and Enter
//! opens one; Home glances at the running stacks only while it shows; the status bar's parts are there on every page.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::tests::window_with;
use super::{Root, Screen};

fn selected(root: &Entity<Root>, vcx: &mut VisualTestContext) -> Option<String> {
    vcx.update(|_, cx| root.read(cx).library.read(cx).selected.clone())
}

fn home(root: &Entity<Root>, vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
    vcx.run_until_parked();
}

/// Down goes to the next card, up back, and Enter opens the selected stack's page.
#[gpui::test]
fn the_arrow_keys_walk_the_cards_and_enter_opens_one(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", None);
    home(&root, vcx);
    let keys: Vec<String> = vcx.update(|_, cx| {
        root.read(cx)
            .library
            .read(cx)
            .pulse
            .cards
            .iter()
            .map(|c| c.key.clone())
            .collect()
    });
    assert!(keys.len() >= 2, "market and acme: {keys:?}");
    assert_eq!(selected(&root, vcx).as_deref(), Some(keys[0].as_str()));
    vcx.simulate_keystrokes("down");
    vcx.run_until_parked();
    assert_eq!(selected(&root, vcx).as_deref(), Some(keys[1].as_str()));
    vcx.simulate_keystrokes("up enter");
    vcx.run_until_parked();
    let screen = vcx.update(|_, cx| root.read(cx).screen.clone());
    assert!(
        matches!(&screen, Screen::Stack(k) if *k.dir().to_string_lossy() == keys[0]),
        "{screen:?}"
    );
}

/// Home glances at the running stacks while it shows, and lets go when another page does.
#[gpui::test]
fn home_glances_only_while_it_shows(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", None);
    home(&root, vcx);
    let glancing =
        |vcx: &mut VisualTestContext| vcx.update(|_, cx| root.read(cx).library.read(cx).glancing());
    assert!(glancing(vcx) > 0, "the running market is glanced at");
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.go_door(doze_desk::containers::doors::Door::Containers, window, cx);
        });
    });
    vcx.run_until_parked();
    assert_eq!(glancing(vcx), 0, "the Containers tab: no glance");
    home(&root, vcx);
    assert!(glancing(vcx) > 0, "back on Home");
}

/// The status bar is on every page: Stacks, Containers and Names, with Doze's own cost at the right.
#[gpui::test]
fn the_status_bar_has_its_parts(cx: &mut TestAppContext) {
    let (_src, root, vcx) = window_with(cx, "market", None);
    home(&root, vcx);
    let labels: Vec<&str> = vcx.update(|_, cx| {
        root.read(cx)
            .status
            .bar
            .segs
            .iter()
            .map(|s| s.label)
            .collect()
    });
    assert_eq!(&labels[..3], ["Stacks", "Containers", "Names"]);
}
