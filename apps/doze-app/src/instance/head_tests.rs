//! The page's buttons are in the window at every size a window can have.
#![allow(clippy::unwrap_used)]

use gpui::{TestAppContext, px, size};

use crate::shell::{Root, Screen};
use crate::source::Source;

#[test]
fn once_doze_stopped_trying_there_is_nothing_to_stop() {
    use super::head::stop_word;
    assert_eq!(
        (stop_word(false), stop_word(true)),
        ("Stop trying", "Turn off")
    );
}

#[gpui::test]
fn the_buttons_stay_in_the_smallest_window(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        let choice = crate::theme::Choice::default();
        let _ = crate::theme::apply(cx, choice, gpui::WindowAppearance::Light);
    });
    let src = Source::fixture("shop", None, None).unwrap();
    src.hub.set_visible(true);
    let key = src.first.clone().unwrap();
    let there = || {
        let st = src.hub.stack(&key);
        st.is_some_and(|s| s.daemon.is_some() && !s.instances.is_empty())
    };
    let start = std::time::Instant::now();
    while !there() {
        assert!(start.elapsed().as_secs() < 10, "the daemon never said");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (hub, first, facts) = (src.hub.clone(), src.first.clone(), src.facts.clone());
    let (root, vcx) = cx.add_window_view(|window, cx| Root::new(hub, first, facts, window, cx));
    vcx.simulate_resize(size(px(760.), px(400.)));
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.refresh(cx);
            r.go(Screen::Instance(key.clone(), "api".into()), window, cx);
        });
    });
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let pin = vcx.debug_bounds("pin").unwrap();
    let restart = vcx.debug_bounds("restart").unwrap();
    for at in [pin, restart] {
        assert!(at.left() > px(0.) && at.right() < px(760.), "{at:?}");
    }
}
