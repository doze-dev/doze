//! Remove… on a doze stack's container against the scripted engine on a real socket: the dialog says its stack makes
//! it again at the next `doze up`, its Turn off (⏎) sends the stack's daemon `off <block>` and the engine no
//! `container.remove`; its Remove still removes, behind the Undo bar; ⌘K's "Remove …" opens the same dialog; and one
//! of the person's own goes straight to the Undo bar, as it did.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::time::Duration;

use gpui::{Entity, VisualTestContext};

use super::Root;
use super::ct_page_tests::{Engine, click, open, until, window};
use crate::source::Source;

/// Well past the Undo bar's time (`containers::undo::UNDO_FOR`, 6 s).
const PAST_UNDO: Duration = Duration::from_secs(60);

fn removes(e: &Engine) -> Vec<String> {
    e.fake
        .seen()
        .into_iter()
        .filter(|l| l.contains(r#""op":"container.remove""#))
        .collect()
}

fn offs(src: &Source) -> Vec<String> {
    src.requests()
        .into_iter()
        .filter(|r| r.op == "off")
        .map(|r| r.db)
        .collect()
}

/// The dialog over the window: its title, its buttons' labels, and the one ⏎ presses.
fn dialog(
    root: &Entity<Root>,
    vcx: &mut VisualTestContext,
) -> (String, Vec<String>, usize, String) {
    vcx.update(|_, cx| {
        let d = root
            .read(cx)
            .dialog()
            .expect("a dialog")
            .read(cx)
            .ask
            .dialog
            .clone();
        let labels = d.buttons.iter().map(|b| b.label.clone()).collect();
        (d.title, labels, d.default, d.sentence[0].text.clone())
    })
}

#[gpui::test]
fn a_stacks_containers_remove_offers_turn_off_and_still_removes(cx: &mut gpui::TestAppContext) {
    let (engine, src, root, c, vcx) = window(cx, "remove");
    open(&c, "market-storefront", vcx);
    click("ct-remove", vcx);
    let (title, labels, default, said) = dialog(&root, vcx);
    assert_eq!(title, "Remove market-storefront?");
    assert_eq!(labels, ["Cancel", "Remove", "Turn off"]);
    assert_eq!(labels[default], "Turn off", "⏎ turns it off");
    assert!(
        said.starts_with(
            "market-storefront belongs to the stack market, which makes it again at the next doze up."
        ),
        "{said}"
    );
    // ⏎: Turn off, asked of market's daemon; the engine is asked to remove nothing.
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    until("the stack's off", || !offs(&src).is_empty());
    assert_eq!(offs(&src), ["storefront"]);
    assert_eq!(super::tests::over(&root, vcx), "", "the dialog closed");
    vcx.executor().advance_clock(PAST_UNDO);
    vcx.run_until_parked();
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        removes(&engine).is_empty(),
        "removed: {:?}",
        removes(&engine)
    );

    // ⌘K's "Remove market-gateway…": its page, the same dialog over it; Remove (← then ⏎) still removes, after Undo.
    super::tests::palette(&root, vcx, "remove market-gateway");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    let (title, labels, ..) = dialog(&root, vcx);
    assert_eq!(
        (title.as_str(), labels.len()),
        ("Remove market-gateway?", 3)
    );
    let page = vcx.update(|_, cx| c.read(cx).open.clone());
    assert_eq!(page.as_deref(), Some("market-gateway"), "over its page");
    vcx.simulate_keystrokes("left enter");
    vcx.run_until_parked();
    assert!(removes(&engine).is_empty(), "the Undo bar first");
    vcx.executor().advance_clock(PAST_UNDO);
    vcx.run_until_parked();
    until("the remove", || !removes(&engine).is_empty());
    let ids = removes(&engine);
    assert_eq!(ids.len(), 1, "{ids:?}");
    assert_eq!(offs(&src), ["storefront"], "Remove asked the stack nothing");

    // One of the person's own: no dialog, straight to the Undo bar.
    open(&c, "happy_kare", vcx);
    click("ct-remove", vcx);
    assert_eq!(super::tests::over(&root, vcx), "");
    assert_eq!(
        vcx.update(|_, cx| c.read(cx).removing().to_vec()),
        ["happy_kare"]
    );
}
