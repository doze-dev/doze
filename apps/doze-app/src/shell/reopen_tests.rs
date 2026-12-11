//! The window closed lets the hub's log ring go (docs/port/weight.md, "A live stack's idle window": the closed app
//! holds no lines nobody can see); opened again, a page with logs reads the daemon's backlog and shows it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use doze_desk::page::logindex::LogIndex;
use doze_desk::{Hub, StackKey};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::inside::Inside;
use super::tests::window;
use super::{Root, Screen};
use crate::logs::LogsView;

/// Whether the logs page `l` has taken in every line the hub's ring holds for its question: as many as a fresh pass
/// over the ring finds. Lines the ring has and the page has not yet taken, or a line taken twice, say no.
pub(super) fn caught_up(l: &Entity<LogsView>, vcx: &mut VisualTestContext) -> bool {
    vcx.update(|_, cx| {
        let v = l.read(cx);
        let events = v.hub.stack(&v.key).map(|s| s.events).unwrap_or_default();
        let mut fresh = LogIndex::new(v.index.query().clone());
        v.hub.with_logs(&v.key, |r| fresh.update(r, &events));
        fresh.len() == v.index.len()
    })
}

/// The lines All logs shows once the hub's ring holds the daemon's whole backlog (`lines`, the fixture script's) and
/// the page has taken all of it in; or, after ten seconds of the wall clock, what it shows then. The hub's threads
/// read the daemon, so the wait is on the wall clock, but for a state that must come (nothing is lost on the way),
/// not for a quiet spell: a loaded machine can pause longer than any quiet spell between two batches.
fn shown(key: &StackKey, root: &Entity<Root>, vcx: &mut VisualTestContext, lines: usize) -> usize {
    let hub = vcx.update(|_, cx| root.read(cx).hub.clone());
    let start = Instant::now();
    loop {
        take(&hub, root, vcx);
        let page = vcx.update(|_, cx| match &root.read(cx).inside {
            Some(Inside::Logs(l)) => Some(l.clone()),
            _ => None,
        });
        let Some(l) = page else { return 0 };
        let full = hub.with_logs(key, |r| r.len()) == Some(lines);
        let n = vcx.update(|_, cx| l.read(cx).index.len());
        if (full && caught_up(&l, vcx)) || start.elapsed() > Duration::from_secs(10) {
            return n;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What the app's `pump` does for a window in use: the hub's batches handed to the window. A logs page reads the ring
/// once when it opens and then only as batches say lines came, so without this a test sees only the lines that
/// landed before the page opened (the backlog races the page: a loaded machine loses). The page takes lines in at
/// most four times a second on the app's timer, so the test's clock is moved on past that.
pub(super) fn take(hub: &Hub, root: &Entity<Root>, vcx: &mut VisualTestContext) {
    while let Ok(batch) = hub.updates().try_recv() {
        vcx.update(|_, cx| root.update(cx, |r, cx| r.apply_now(&batch, cx)));
    }
    vcx.executor().advance_clock(Duration::from_millis(250));
    vcx.run_until_parked();
}

#[gpui::test]
fn reopened_after_a_close_all_logs_shows_the_lines_again(cx: &mut TestAppContext) {
    let (src, root, vcx) = window(cx, "shop");
    vcx.update(|window, cx| root.update(cx, |r, cx| r.open_logs(window, cx)));
    assert!(vcx.update(|_, cx| matches!(root.read(cx).screen, Screen::Logs(_))));
    let (key, lines) = (src.first.clone().unwrap(), src.script_lines());
    assert!(lines > 0, "the fixture's script prints lines");
    let before = shown(&key, &root, vcx, lines);
    assert!(before > 0, "All logs shows the fixture's lines");

    // Closed, as the app closes it (`app::run`'s window-closed hook): the window's pages go, the hub hides.
    vcx.update(|window, _| window.remove_window());
    drop(root);
    cx.run_until_parked();
    cx.update(|_| {}); // effects flushed: the window's entities released
    src.hub.set_visible(false);
    let start = Instant::now();
    while src.hub.with_logs(&key, |r| r.len()) != Some(0) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the ring kept its lines; logs watchers {}",
            src.hub.watchers(&key, doze_control::Topic::Logs)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        src.hub.stack(&key).unwrap().link.is_live(),
        "the menu bar still follows the stack"
    );

    // Opened again, on All logs: the daemon's backlog, shown.
    let (hub, first, facts) = (src.hub.clone(), src.first.clone(), src.facts.clone());
    let (root, vcx) = cx.add_window_view(|window, cx| Root::new(hub, first, facts, window, cx));
    src.hub.set_visible(true);
    vcx.update(|window, cx| root.update(cx, |r, cx| r.open_logs(window, cx)));
    assert_eq!(
        shown(&key, &root, vcx, lines),
        before,
        "the same lines, once each"
    );
}
