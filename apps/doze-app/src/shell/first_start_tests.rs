//! A database at work on its first start, in the window: every road to a stop asks before anything is sent, and Enter sends
//! nothing.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use doze_control::Verb;
use doze_desk::act::StackAction;
use gpui::TestAppContext;

use super::Screen;
use super::tests::{over, window_with};

const DB: &str = "orders-reporting-database";

#[gpui::test]
fn no_road_cuts_a_first_start_unasked(cx: &mut TestAppContext) {
    let (src, root, vcx) = window_with(cx, "first-start", None);
    let key = src.first.clone().unwrap();
    vcx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Stack(key.clone()), window, cx)));
    vcx.run_until_parked();
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    let sent = || {
        let all = src.requests();
        let verbs = all.iter().filter_map(|r| Verb::parse(&r.op));
        verbs.count()
    };

    type Road = (
        &'static str,
        fn(&mut crate::act::Acts, &doze_desk::StackKey, &mut gpui::Context<crate::act::Acts>),
    );
    let roads: [Road; 9] = [
        ("Sleep all", |a, k, cx| a.sleep_all(k, cx)),
        ("sleep, no name", |a, k, cx| a.verb(k, "", Verb::Sleep, cx)),
        ("sleep", |a, k, cx| a.verb(k, DB, Verb::Sleep, cx)),
        ("the menu's sleep", |a, k, cx| {
            a.run_verbs(k, Verb::Sleep, vec![String::new()], cx)
        }),
        ("a notification's restart", |a, k, cx| {
            a.run_verbs(k, Verb::Restart, vec![DB.into()], cx)
        }),
        ("off", |a, k, cx| {
            a.run_verbs(k, Verb::Off, vec![DB.into()], cx)
        }),
        ("stop", |a, k, cx| a.stack(k, StackAction::Down, cx)),
        ("stop it now", |a, k, cx| {
            a.run_stack(k, StackAction::DownNow, cx)
        }),
        ("restart the stack", |a, k, cx| {
            a.run_stack(k, StackAction::Restart, cx)
        }),
    ];
    for (what, road) in roads {
        vcx.update(|_, cx| acts.update(cx, |a, cx| road(a, &key, cx)));
        vcx.run_until_parked();
        assert_eq!(over(&root, vcx), "dialog", "{what}");
        let said = vcx.update(|_, cx| {
            root.read(cx)
                .dialog()
                .unwrap()
                .read(cx)
                .ask
                .dialog
                .cuts
                .clone()
        });
        assert_eq!(said, [DB], "{what}");
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        assert_ne!(over(&root, vcx), "dialog", "{what}: Enter closes it");
        assert_eq!(sent(), 0, "{what}: and sends nothing");
        let busy = vcx.update(|_, cx| acts.read(cx).busy_of(&key));
        assert_eq!(busy, None, "{what}");
    }

    // The yes is one: it is not asked a second time.
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.sleep_all(&key, cx)));
    vcx.run_until_parked();
    vcx.simulate_keystrokes("left enter");
    let start = Instant::now();
    while sent() == 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "never sent");
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_ne!(over(&root, vcx), "dialog");
}
