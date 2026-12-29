//! A project on a disk that does not answer: the window draws and answers all the same, the other projects read as
//! ever, and that one's card says what is wrong.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use gpui::TestAppContext;

use super::Screen;
use super::tests::window_from;
use crate::source::Source;
use doze_desk::{OnDisk, Reader};

/// acme's folder never answers; whoever reads a folder on the test's thread, which draws, fails the test.
fn dead_acme() -> Reader {
    let draws = std::thread::current().id();
    let read = move |dir: &std::path::Path, was: Option<&OnDisk>| {
        assert_ne!(std::thread::current().id(), draws, "read as it draws");
        while dir.ends_with("acme") {
            std::thread::park();
        }
        OnDisk::read(dir, was)
    };
    Reader::with(read).silent_after(Duration::from_millis(300))
}

#[gpui::test]
fn one_dead_disk_holds_up_only_its_own_project(cx: &mut TestAppContext) {
    let src = Source::fixture_reading("market", dead_acme()).unwrap();
    let (src, root, vcx) = window_from(cx, src);
    let named = |name: &str| src.hub.stacks().into_iter().find(|s| s.name == name);
    let start = Instant::now();
    while !(named("acme").unwrap().folder.silent.is_some()
        && named("market").unwrap().folder.looked)
    {
        assert!(start.elapsed() < Duration::from_secs(10), "never said");
        std::thread::sleep(Duration::from_millis(20));
    }
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.go(Screen::Library, window, cx);
            r.refresh(cx);
        });
    });
    vcx.run_until_parked();
    let needs: Vec<(String, String)> = vcx.update(|_, cx| {
        let l = root.read(cx).library.read(cx);
        let cards = l.pulse.cards.iter();
        cards
            .map(|c| (c.name.clone(), c.state.first().unwrap().text.clone()))
            .collect()
    });
    let need = |n: &str| needs.iter().find(|(c, _)| c == n).unwrap().1.as_str();
    assert_eq!(need("acme"), "folder does not answer");
    assert_ne!(need("market"), "folder does not answer");
    // It needs the person: Home does not say that all is quiet.
    let (needs, title) = vcx.update(|_, cx| {
        let head = &root.read(cx).library.read(cx).pulse.head;
        (head.needs, head.title.clone())
    });
    assert!(needs, "{title}");
    // Its own page opens too, and the way back.
    for name in ["acme", "market", "acme"] {
        let key = named(name).unwrap().key;
        vcx.update(|window, cx| {
            root.update(cx, |r, cx| r.go(Screen::Stack(key), window, cx));
        });
        vcx.simulate_keystrokes("5");
        vcx.run_until_parked();
    }
}
