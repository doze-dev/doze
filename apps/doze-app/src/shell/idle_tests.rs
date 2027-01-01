//! A window draws only what someone could see change. While frames keep coming, even one a second, the GPU driver
//! keeps about 150 MB for the process: a dozing row's countdown read again
//! every second held an open, untouched window at 225 MB. So a window in use counts down to the second; one on screen
//! but untouched writes its words to the minute and draws when they change; a hidden one draws nothing. These run the
//! app's time and the hub's clock on together, so a countdown counts down here as it does on screen, and the fixture
//! daemon sends its meters every second of that time (a `-stale` one goes quiet).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext, WindowVisibility, point, px};

use super::tests::{settle, window, window_with};
use super::{BOOKS, RENDERS, Root, SIGNED, Screen, TAKEN, attention};
use crate::source::Source;

fn renders() -> u64 {
    RENDERS.with(std::cell::Cell::get)
}

/// One step of time for the app and the hub alike, as a frame loop would: timers fire, frames asked for are
/// delivered, dirty windows draw. Each whole second, a live daemon's meters.
fn step(src: &Source, vcx: &mut VisualTestContext, ms: u64) {
    src.skew(ms);
    vcx.executor().advance_clock(Duration::from_millis(ms));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
}

/// Lets `ms` of time pass a tenth of a second at a time. Returns the frames drawn.
fn pass(src: &Source, vcx: &mut VisualTestContext, ms: u64) -> u64 {
    let before = renders();
    for i in 1..=ms / 100 {
        step(src, vcx, 100);
        if i % 10 == 0 {
            src.beat();
        }
    }
    renders() - before
}

/// A stack's page, settled: its first batches in, its fades done.
fn settled<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (Source, Entity<Root>, &'a mut VisualTestContext) {
    let (src, root, vcx) = window(cx, name);
    // Every script played and taken in, the page read again, and the hub's clock held: what the test's time does
    // next is all that moves.
    settle(&src, &root, vcx);
    pass(&src, vcx, 2_000);
    (src, root, vcx)
}

fn market(cx: &mut TestAppContext) -> (Source, Entity<Root>, &mut VisualTestContext) {
    settled(cx, "market")
}

/// The dozing instance (a countdown that moves with time alone, else these tests prove nothing): its name, and what
/// its row says, to the minute, as a window glanced at writes it.
fn dozing(root: &Entity<Root>, vcx: &mut VisualTestContext) -> (String, String) {
    vcx.update(|_, cx| {
        let r = root.read(cx);
        let k = r.key().cloned().unwrap();
        let st = r.hub.stack(&k).unwrap();
        let snap = st.words();
        let v = snap
            .instances
            .iter()
            .find(|v| v.state == doze_display::State::Idle && v.idle_since.is_some())
            .expect("market has a dozing instance");
        let (said, _) = doze_display::coarse(|| doze_display::because(v, &snap, r.hub.now()));
        (v.name.clone(), said)
    })
}

/// The stale banner over the stack's page, if it shows.
fn banner(root: &Entity<Root>, vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| root.read(cx).overview.read(cx).home.banner.text.clone())
}

/// Everything the stack's page shows (its head, rows and banner, and the Map's cards), as text.
fn shown(root: &Entity<Root>, vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| {
        let o = root.read(cx).overview.read(cx);
        format!("{:?}\n{:?}", o.home, o.page)
    })
}

/// Lets `ms` pass a tenth of a second at a time, asserting that every frame drawn is a change of what the page says
/// (one frame each). Returns the frames, and when (ms from now) the page changed.
fn watched(
    src: &Source,
    root: &Entity<Root>,
    vcx: &mut VisualTestContext,
    ms: u64,
) -> (u64, Vec<u64>) {
    let (mut page, mut changes, mut frames) = (shown(root, vcx), Vec::new(), 0);
    for i in 1..=ms / 100 {
        let before = renders();
        step(src, vcx, 100);
        if i % 10 == 0 {
            src.beat();
        }
        let drew = renders() - before;
        let now = shown(root, vcx);
        if now == page {
            assert_eq!(drew, 0, "a frame at {} ms with nothing changed", i * 100);
        } else {
            // One change can land in two parts within the moment (the page, then Needs you, built off the UI thread):
            // two draws here, one on a screen that draws at most once a display refresh.
            assert!(drew <= 2, "{drew} frames for one change at {} ms", i * 100);
            changes.push(i * 100);
            page = now;
        }
        frames += drew;
    }
    (frames, changes)
}

#[gpui::test]
fn a_window_glanced_at_draws_only_when_its_words_change(cx: &mut TestAppContext) {
    let (src, root, vcx) = market(cx);
    assert!(
        !vcx.update(|w, _| w.is_window_active()),
        "not the key window"
    );
    assert!(attention::visible(), "on screen: the window is glanced at");
    let start = dozing(&root, vcx).1;
    assert!(
        start.starts_with("sleeps in ") && start.ends_with('m'),
        "to the minute: {start}"
    );
    // Three minutes, a tenth of a second at a time: every frame is a change of what the page says, and what it says
    // changes only as a word to the minute does (the countdown running out, an "up 18m" turning 19m), not every second.
    let (frames, changes) = watched(&src, &root, vcx, 180_000);
    assert_ne!(dozing(&root, vcx).1, start, "the countdown never moved");
    assert!(frames >= 1, "the countdown ran out, and nothing was drawn");
    eprintln!("glanced at for 180 s: {frames} frames, changes at {changes:?} ms");
    assert!(
        changes.len() <= 5,
        "{} changes in 180 s (at {changes:?} ms)",
        changes.len()
    );
    // Never two changes within a few seconds of each other unless both are due: no second-by-second reading.
    let close = changes.windows(2).filter(|w| w[1] - w[0] < 5_000).count();
    assert!(close <= 1, "changes {changes:?} ms");
    assert_eq!(banner(&root, vcx), "", "a live daemon is not stale");
}

#[gpui::test]
fn a_hidden_window_draws_nothing_and_catches_up_when_shown(cx: &mut TestAppContext) {
    let (src, root, vcx) = market(cx);
    let before = dozing(&root, vcx).1;
    vcx.simulate_visibility_change(WindowVisibility::Hidden);
    vcx.run_until_parked();
    assert!(!src.hub.visible(), "a hidden window asks for no meters");
    let page = shown(&root, vcx);
    assert_eq!(pass(&src, vcx, 150_000), 0, "frames drawn while hidden");
    assert_eq!(shown(&root, vcx), page, "a hidden page is not read");
    // Shown again (the redraw comes as the platform says so), what changed meanwhile is read and drawn.
    let first = renders();
    vcx.simulate_visibility_change(WindowVisibility::Visible);
    let drawn = renders() - first + pass(&src, vcx, 1_000);
    assert!(src.hub.visible(), "shown, the meters come back");
    assert!(drawn >= 1, "shown again, what changed is drawn");
    assert_ne!(shown(&root, vcx), page, "the page caught up");
    assert_ne!(
        dozing(&root, vcx).1,
        before,
        "the countdown moved on meanwhile"
    );
}

#[gpui::test]
fn a_frozen_daemon_says_so_on_a_window_glanced_at_in_one_frame(cx: &mut TestAppContext) {
    let (src, root, vcx) = settled(cx, "market-stale");
    // The daemon went quiet when its script ended, two seconds ago: not old yet.
    assert_eq!(banner(&root, vcx), "", "fresh at first");
    let drawn = pass(&src, vcx, 10_000);
    assert_eq!(
        banner(&root, vcx),
        "last update <1m ago",
        "the banner, to the minute"
    );
    assert_eq!(drawn, 1, "one frame says it, and nothing ticks after");
    // It turns "1m ago" at the first step of the 30 s grid once the minute comes (`clock::glance::SLOT`); until then
    // only words to the minute change (the banner's, the countdown running out, the rows' "up"), on the grid, a frame
    // each, and nothing between them.
    let (_, changes) = watched(&src, &root, vcx, 90_000);
    eprintln!("the minute after the banner: changes at {changes:?} ms");
    assert!(changes.len() <= 4, "changes at {changes:?} ms");
    assert_eq!(banner(&root, vcx), "last update 1m ago");
}

#[gpui::test]
fn a_window_in_use_counts_down_to_the_second_and_to_the_minute_when_left(cx: &mut TestAppContext) {
    let (src, root, vcx) = market(cx);
    // Glanced at: "sleeps in <1m" holds for the rest of the countdown.
    assert_eq!(pass(&src, vcx, 3_000), 0, "frames while glanced at");
    // A touch: the countdown to the second at once, then every second.
    vcx.update(|w, _| w.activate_window());
    vcx.run_until_parked();
    let used = pass(&src, vcx, 5_000);
    assert!(used >= 4, "{used} frames in 5 s of use");
    let (_, said) = vcx.update(|_, cx| {
        let r = root.read(cx);
        let st = r.hub.stack(r.key().unwrap()).unwrap();
        let snap = st.words();
        let v = snap
            .instances
            .iter()
            .find(|v| v.state == doze_display::State::Idle && v.idle_since.is_some())
            .unwrap();
        // The frame was drawn up to a second before this read: either second's words are the right ones.
        let now = r.hub.now();
        let earlier = now - std::time::Duration::from_secs(1);
        (
            (),
            [
                doze_display::because(v, &snap, now),
                doze_display::because(v, &snap, earlier),
            ],
        )
    });
    let text = shown(&root, vcx);
    assert!(
        said.iter().any(|s| text.contains(s.as_str())),
        "in use, to the second: {said:?}"
    );
    // Left alone: once no longer in use, the words go to the minute in one frame, then nothing while they hold.
    pass(&src, vcx, attention::FOR.as_millis() as u64);
    assert!(
        shown(&root, vcx).contains("sleeps in <1m"),
        "left alone, to the minute"
    );
    assert_eq!(pass(&src, vcx, 3_000), 0, "frames once left alone");
}

#[gpui::test]
fn an_instance_page_reads_its_countdown_once_a_second_not_more(cx: &mut TestAppContext) {
    let (src, root, vcx) = market(cx);
    let name = dozing(&root, vcx).0;
    vcx.update(|w, _| w.activate_window());
    vcx.update(|window, cx| root.update(cx, |r, cx| r.open_instance(&name, window, cx)));
    vcx.run_until_parked();
    pass(&src, vcx, 2_000);
    let before = crate::instance::tick::TICKS.with(std::cell::Cell::get);
    pass(&src, vcx, 10_000);
    let ticks = crate::instance::tick::TICKS.with(std::cell::Cell::get) - before;
    // One loop: ten reads in ten seconds (the old loop started another on each read, doubling every second).
    assert!((9..=11).contains(&ticks), "{ticks} reads in 10 s");
}

#[gpui::test]
fn hands_off_keeps_a_persons_keys_and_pointer_out(cx: &mut TestAppContext) {
    let (src, root, vcx) = market(cx);
    crate::handsoff::set();
    vcx.update(|_, cx| crate::handsoff::guard_keys(cx));
    vcx.update(|w, _| w.refresh());
    vcx.run_until_parked();
    let over = |vcx: &mut VisualTestContext| vcx.update(|_, cx| root.read(cx).overlay.is_some());
    // A person's ⌘K reaches nothing; the driver's does.
    vcx.simulate_keystrokes("cmd-k");
    assert!(!over(vcx), "a person's key opened something");
    crate::handsoff::sending(|| vcx.simulate_keystrokes("cmd-k"));
    assert!(over(vcx), "the driver's key did not get through");
    // A person's pointer is not even heard: the window stays untouched.
    attention::key(true, vcx.executor().now());
    pass(&src, vcx, attention::FOR.as_millis() as u64 + 1_000);
    vcx.simulate_mouse_move(point(px(400.), px(300.)), None, gpui::Modifiers::default());
    assert!(
        !attention::attended(vcx.executor().now()),
        "a person's pointer got in"
    );
    crate::handsoff::sending(|| {
        vcx.simulate_mouse_move(point(px(410.), px(300.)), None, gpui::Modifiers::default())
    });
    assert!(
        attention::attended(vcx.executor().now()),
        "the driver's pointer did not get through"
    );
}

#[gpui::test]
fn the_pointer_over_a_window_that_is_not_key_draws_nothing(cx: &mut TestAppContext) {
    let (_src, root, vcx) = market(cx);
    dozing(&root, vcx);
    let before = renders();
    for i in 0..20 {
        let x = 300. + 10. * i as f32;
        vcx.simulate_mouse_move(point(px(x), px(300.)), None, gpui::Modifiers::default());
    }
    vcx.run_until_parked();
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    assert_eq!(
        renders() - before,
        0,
        "frames drawn for a pointer over a window that is not key"
    );
}

#[gpui::test]
fn the_meters_stream_while_the_window_shows(cx: &mut TestAppContext) {
    let (src, _root, vcx) = market(cx);
    assert!(src.hub.visible(), "on screen, untouched: the meters come");
    vcx.update(|w, _| w.activate_window());
    vcx.run_until_parked();
    assert!(src.hub.visible(), "in use: the meters come");
    vcx.simulate_visibility_change(WindowVisibility::Hidden);
    vcx.run_until_parked();
    assert!(!src.hub.visible(), "hidden: no meters");
    vcx.simulate_visibility_change(WindowVisibility::Visible);
    vcx.run_until_parked();
    assert!(src.hub.visible(), "shown again: they come back");
}

/// One hub-level batch of `part` every two seconds for a minute, as the containers engine's meter thread sends
/// while its VM is awake. Returns how many times the window took batches in.
fn engine_minute(
    src: &Source,
    root: &Entity<Root>,
    vcx: &mut VisualTestContext,
    part: doze_desk::Parts,
) -> u64 {
    let before = TAKEN.with(std::cell::Cell::get);
    for _ in 0..30 {
        pass(src, vcx, 2_000);
        let mut b = doze_desk::Batch::default();
        b.add(doze_desk::Changed {
            key: None,
            parts: part,
        });
        vcx.update(|_, cx| root.update(cx, |r, cx| r.apply(&b, cx)));
        vcx.run_until_parked();
    }
    TAKEN.with(std::cell::Cell::get) - before
}

/// An awake containers VM samples its meters every two seconds. A window glanced at takes those in on its grid
/// (twice a minute, with a live stack's own), not one by one: told as a change of the engine's state, as they
/// were, they were taken in thirty times a minute, each one a chance to draw.
#[gpui::test]
fn a_window_glanced_at_takes_the_engines_meters_in_on_its_grid(cx: &mut TestAppContext) {
    let (src, root, vcx) = market(cx);
    assert!(attention::visible() && !vcx.update(|w, _| w.is_window_active()));
    let meters = engine_minute(&src, &root, vcx, doze_desk::Parts::ENGINE_METERS);
    let state = engine_minute(&src, &root, vcx, doze_desk::Parts::ENGINE);
    eprintln!(
        "glanced at for 60 s with a sample every 2 s: taken in {meters} times as meters, {state} as state"
    );
    assert!(
        meters <= 3,
        "the engine's meters were taken in {meters} times in a minute"
    );
    assert!(
        state >= 25,
        "a change of the engine's state waited for the grid: {state}"
    );
}

/// A stack that prints sends a batch of log lines up to sixty times a second. None of them changes a tab, a task's
/// result, Needs you or the status line, so the window keeps none of those books for them; a batch that may have
/// changed an instance has them kept.
#[gpui::test]
fn a_batch_of_log_lines_keeps_none_of_the_windows_books(cx: &mut TestAppContext) {
    let (_src, root, vcx) = market(cx);
    vcx.update(|w, _| w.activate_window());
    vcx.run_until_parked();
    let key = vcx.update(|_, cx| root.read(cx).key().cloned().unwrap());
    let mut send = |parts: doze_desk::Parts, times: u64| {
        let before = BOOKS.with(std::cell::Cell::get);
        for _ in 0..times {
            let mut b = doze_desk::Batch::default();
            b.add(doze_desk::Changed::stack(&key, parts));
            vcx.update(|_, cx| root.update(cx, |r, cx| r.apply_now(&b, cx)));
        }
        BOOKS.with(std::cell::Cell::get) - before
    };
    let logs = send(doze_desk::Parts::LOGS, 60);
    let console = send(doze_desk::Parts::CONSOLE | doze_desk::Parts::LOGS, 60);
    let instances = send(doze_desk::Parts::INSTANCES | doze_desk::Parts::LOGS, 3);
    let meters = send(doze_desk::Parts::STATS, 3);
    eprintln!(
        "books kept: {logs} for 60 batches of logs, {console} of console lines, {instances}/3 of instances, {meters}/3 of meters"
    );
    assert_eq!((logs, console), (0, 0));
    assert_eq!((instances, meters), (3, 3));
}

/// A window glanced at keeps what comes for its grid. Lines that stream after a stack's state was heard are no reason to
/// look at every stack again: that is done once for the batch that may have changed one.
#[gpui::test]
fn lines_that_stream_have_no_stack_looked_at(cx: &mut TestAppContext) {
    let (_src, root, vcx) = market(cx);
    let key = vcx.update(|_, cx| root.read(cx).key().cloned().unwrap());
    let mut send = |parts: doze_desk::Parts, times: u64| {
        let before = SIGNED.with(std::cell::Cell::get);
        for _ in 0..times {
            let mut b = doze_desk::Batch::default();
            b.add(doze_desk::Changed::stack(&key, parts));
            vcx.update(|_, cx| root.update(cx, |r, cx| r.apply(&b, cx)));
        }
        SIGNED.with(std::cell::Cell::get) - before
    };
    assert_eq!(send(doze_desk::Parts::INSTANCES, 1), 1);
    assert_eq!(send(doze_desk::Parts::LOGS, 60), 0);
    assert_eq!(send(doze_desk::Parts::INSTANCES, 2), 2);
}

/// The Containers tab is drawn inside Home's view. A figure that moves on Home alone draws nothing while the tab shows,
/// and is there when Home shows again.
#[gpui::test]
fn what_moves_on_home_alone_draws_no_frame_on_the_containers_tab(cx: &mut TestAppContext) {
    let (src, root, vcx) = window_with(cx, "market", Some("day"));
    settle(&src, &root, vcx);
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    pass(&src, vcx, 2_000);
    let own = |bytes: u64, vcx: &mut VisualTestContext| {
        let before = renders();
        vcx.update(|_, cx| {
            let l = root.read(cx).library.clone();
            l.update(cx, |l, cx| {
                let mut fed = l.fed.clone();
                fed.own.bytes = Some(bytes);
                l.feed(fed, cx);
            });
        });
        vcx.run_until_parked();
        renders() - before
    };
    let drawn: u64 = (1..=10_u64).map(|i| own(i * 50_000_000, vcx)).sum();
    assert_eq!(drawn, 0, "frames for Home's figures behind the tab");
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Library, window, cx)));
    vcx.run_until_parked();
    assert!(own(900_000_000, vcx) >= 1, "Home draws its own");
}
