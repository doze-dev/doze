//! The page of a folder with no doze.hcl, in a gpui test window.
#![allow(clippy::unwrap_used)]

use gpui::TestAppContext;

use crate::shell::Root;
use crate::source::Source;

/// The key 2 opens the recipes in the browser, asks nothing and writes nothing.
#[gpui::test]
fn add_one_thing_opens_the_recipes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        let _ = crate::theme::apply(
            cx,
            crate::theme::Choice::default(),
            gpui::WindowAppearance::Light,
        );
        let keys = crate::actions::keymap(cx);
        cx.bind_keys(keys);
    });
    let src = Source::fixture("shop", None, None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (hub, first, facts) = (src.hub.clone(), src.first.clone(), src.facts.clone());
    let (root, vcx) = cx.add_window_view(|window, cx| Root::new(hub, first, facts, window, cx));
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| r.open_dir(dir.path(), None, window, cx));
    });
    vcx.run_until_parked();
    assert_eq!(vcx.opened_url(), None);
    vcx.simulate_keystrokes("2");
    vcx.run_until_parked();
    assert_eq!(vcx.opened_url().as_deref(), Some(doze_desk::act::RECIPES));
    assert!(root.read_with(vcx, |r, _| r.dialog().is_none()));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
