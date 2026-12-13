//! The "older doze" banner follows what the daemon said in its hello: the shop fixture's daemon says the app's own doze
//! and gets none; `shop-older`'s says v0.1.0 (an older module protocol) and gets the banner with Restart. Nothing runs
//! `ps` or the program file.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

use crate::shell::{Root, Screen};
use crate::source::Source;

fn page<'a>(
    cx: &'a mut TestAppContext,
    fixture: &str,
) -> (Source, Entity<Root>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        let _ = crate::theme::apply(
            cx,
            crate::theme::Choice::default(),
            gpui::WindowAppearance::Light,
        );
    });
    let src = Source::fixture(fixture, None, None).unwrap();
    src.hub.set_visible(true);
    let key = src.first.clone().unwrap();
    let start = Instant::now();
    while !src.hub.stack(&key).is_some_and(|s| s.daemon.is_some()) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the daemon never said"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let (hub, first, facts) = (src.hub.clone(), src.first.clone(), src.facts.clone());
    let (root, vcx) = cx.add_window_view(|window, cx| Root::new(hub, first, facts, window, cx));
    vcx.simulate_resize(size(px(1280.), px(800.)));
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.refresh(cx);
            r.go(Screen::Stack(key), window, cx);
        });
    });
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    (src, root, vcx)
}

#[gpui::test]
fn a_daemon_on_the_apps_own_doze_gets_no_banner(cx: &mut TestAppContext) {
    let (_src, root, vcx) = page(cx, "shop");
    vcx.update(|_, cx| assert_eq!(root.read(cx).overview.read(cx).home.skew, None));
}

#[gpui::test]
fn a_daemon_an_older_doze_left_running_gets_the_banner(cx: &mut TestAppContext) {
    let (_src, root, vcx) = page(cx, "shop-older");
    vcx.update(|_, cx| {
        let sk = root.read(cx).overview.read(cx).home.skew.clone().unwrap();
        assert_eq!(sk.whose, doze_desk::skew::Whose::Daemon);
        assert_eq!(sk.version.as_deref(), Some("v0.1.0"));
        assert!(
            sk.text
                .starts_with("This stack's daemon runs doze v0.1.0, older than the app's"),
            "{}",
            sk.text
        );
    });
}
