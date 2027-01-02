//! The Files tab while what was asked for is read, against the scripted engine on a real socket: the page stays as it
//! was for a moment, then says that it reads; an answer for what is no longer asked for is dropped.

use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use super::{line, window};
use crate::containers::{ContainersView, PageTab};
use doze_desk::containers::files::{Listed, Preview};

/// The folder shown, whether its entries are, the file picked, whether its text is, and whether the page says it reads.
type Seen = (String, bool, Option<String>, bool, bool);

fn seen(c: &Entity<ContainersView>, vcx: &mut VisualTestContext) -> Seen {
    vcx.update(|_, cx| {
        let f = &c.read(cx).files;
        let picked = f.picked.as_ref();
        (
            f.at.1.clone(),
            matches!(f.listed, Some(Listed::Shown(_))),
            picked.map(|(p, _)| p.clone()),
            picked.is_some_and(|(_, p)| matches!(p, Some(Preview::Text(_)))),
            f.slow,
        )
    })
}

fn at(folder: &str, picked: Option<&str>) -> Seen {
    let picked = picked.map(str::to_owned);
    (
        folder.to_owned(),
        true,
        picked.clone(),
        picked.is_some(),
        false,
    )
}

/// Waits on the real threads that ask the engine.
fn becomes(c: &Entity<ContainersView>, vcx: &mut VisualTestContext, want: &Seen) {
    let start = Instant::now();
    loop {
        vcx.run_until_parked();
        let now = seen(c, vcx);
        if now == *want {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{now:?}, not {want:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ms(vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    vcx.run_until_parked();
}

/// The Files tab of a container on the engine `name`, its root read, every folder empty and every file the same.
fn files<'a>(
    name: &str,
    cx: &'a mut TestAppContext,
) -> (
    super::Engine,
    crate::source::Source,
    Entity<ContainersView>,
    &'a mut VisualTestContext,
) {
    let (engine, src, _root, c, vcx) = window(cx, name);
    vcx.executor().allow_parking();
    crate::aside::for_real_here();
    let files = json!({"path": "/", "entries": [], "total": 0});
    let text = json!({"path": "/a", "size": 2, "mtime_secs": 0, "offset": 0, "bytes": "aGk="});
    for (op, ok) in [
        ("container.files", json!({"files": files})),
        ("container.read", json!({"chunk": text})),
    ] {
        engine.fake.answer(&line(op, json!([{"ok": ok}]))).unwrap();
    }
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open("happy_kare", PageTab::Files, cx)));
    becomes(&c, vcx, &at("/", None));
    (engine, src, c, vcx)
}

/// A file pressed while a folder is read: the folder does not come beside it, unless the file is in it.
#[gpui::test]
fn the_last_press_wins(cx: &mut TestAppContext) {
    let (engine, _src, c, vcx) = files("files-press", cx);
    let press = |folder: &'static str, file: &'static str, vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            c.update(cx, |v, cx| {
                v.files_go(folder, false, cx);
                v.files_pick(file, cx);
            });
        });
    };
    // The folder is read after the file, then before it.
    for held in ["container.files", "container.read"] {
        engine.fake.hold(held);
        press("/etc", "/motd", vcx);
        std::thread::sleep(Duration::from_millis(50));
        ms(vcx, 100);
        engine.fake.let_go(held);
        becomes(&c, vcx, &at("/", Some("/motd")));
        std::thread::sleep(Duration::from_millis(50));
        ms(vcx, 500);
        assert_eq!(seen(&c, vcx), at("/", Some("/motd")), "{held}");
        vcx.update(|_, cx| c.update(cx, |v, cx| v.files_unpick(cx)));
    }
    press("/etc", "/etc/hosts", vcx);
    becomes(&c, vcx, &at("/etc", Some("/etc/hosts")));
}

#[gpui::test]
fn a_folder_and_a_file_stay_until_the_next_is_read(cx: &mut TestAppContext) {
    let (engine, _src, c, vcx) = files("files", cx);
    let go = |path: &'static str, vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| c.update(cx, |v, cx| v.files_go(path, false, cx)));
    };
    let pick = |path: &'static str, vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| c.update(cx, |v, cx| v.files_pick(path, cx)));
    };
    pick("/motd", vcx);
    becomes(&c, vcx, &at("/", Some("/motd")));

    // A slow folder: the page as it was, the file beside it too, then the word.
    engine.fake.hold("container.files");
    go("/etc", vcx);
    ms(vcx, 150);
    assert_eq!(seen(&c, vcx), at("/", Some("/motd")));
    ms(vcx, 60);
    assert_eq!(seen(&c, vcx), ("/etc".into(), false, None, false, true));
    engine.fake.let_go("container.files");
    becomes(&c, vcx, &at("/etc", None));

    // Another folder asked for before the first is read: only that one comes.
    engine.fake.hold("container.files");
    go("/usr", vcx);
    ms(vcx, 100);
    go("/var", vcx);
    ms(vcx, 150);
    assert_eq!(seen(&c, vcx), at("/etc", None));
    engine.fake.let_go("container.files");
    becomes(&c, vcx, &at("/var", None));
    std::thread::sleep(Duration::from_millis(50));
    ms(vcx, 500);
    assert_eq!(seen(&c, vcx), at("/var", None));

    // A file beside the folder, then a slow one in its place.
    pick("/var/a", vcx);
    becomes(&c, vcx, &at("/var", Some("/var/a")));
    engine.fake.hold("container.read");
    pick("/var/b", vcx);
    ms(vcx, 150);
    assert_eq!(seen(&c, vcx), at("/var", Some("/var/a")));
    ms(vcx, 60);
    let reading = ("/var".into(), true, Some("/var/b".into()), false, false);
    assert_eq!(seen(&c, vcx), reading);
    engine.fake.let_go("container.read");
    becomes(&c, vcx, &at("/var", Some("/var/b")));

    // Closed while the next is read: nothing opens after.
    engine.fake.hold("container.read");
    pick("/var/a", vcx);
    vcx.update(|_, cx| c.update(cx, |v, cx| v.files_unpick(cx)));
    engine.fake.let_go("container.read");
    std::thread::sleep(Duration::from_millis(50));
    ms(vcx, 500);
    assert_eq!(seen(&c, vcx), at("/var", None));
}
