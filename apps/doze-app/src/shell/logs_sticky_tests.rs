//! Both log views in a gpui test window, a container's (blog-api-1's long kept log, from the made-up machine's engine state)
//! and an instance's (lines a fixture daemon prints): the page's head and the toolbar stay where they are while the
//! lines scroll under them; at the end the newest line stays in view as lines arrive; scrolled up, the place holds and
//! the way back to the end shows; and what find finds is scrolled into view.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::time::{Duration, Instant, SystemTime};

use doze_control::{Frame, LogFrame, Timestamp};
use gpui::{
    Bounds, Entity, Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px,
};

use super::reopen_tests::{caught_up, take};
use super::tests::{window, window_with};
use super::{Root, Screen};
use crate::containers::{ContainersView, PageTab};
use crate::logs::LogsView;
use crate::logs::tail::{JUMP, TOOLBAR};
use crate::source::Source;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
}

fn bounds(selector: &'static str, vcx: &mut VisualTestContext) -> Bounds<Pixels> {
    vcx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

/// A turn of the wheel at `at`: up (`dy` > 0) moves the lines down, towards the oldest.
fn wheel(at: gpui::Point<Pixels>, dy: f32, vcx: &mut VisualTestContext) {
    vcx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: Modifiers::none(),
        ..ScrollEvent::default()
    });
    settle(vcx);
}

/// A point among the lines: under the toolbar, well inside the list.
fn among_lines(vcx: &mut VisualTestContext) -> gpui::Point<Pixels> {
    let bar = bounds(TOOLBAR, vcx);
    point(bar.center().x, bar.bottom() + px(160.))
}

fn container_logs(
    cx: &mut TestAppContext,
) -> (Source, Entity<ContainersView>, &mut VisualTestContext) {
    let (src, root, vcx) = window_with(cx, "market", Some("day"));
    vcx.update(|window, cx| root.update(cx, |r, cx| r.go(Screen::Containers, window, cx)));
    let c = vcx.update(|_, cx| root.read(cx).containers.clone());
    vcx.update(|_, cx| c.update(cx, |v, cx| v.open("blog-api-1", PageTab::Logs, cx)));
    settle(vcx);
    settle(vcx);
    (src, c, vcx)
}

/// What the container's list shows: how many lines, the first in view, and whether the end is in view.
fn place(c: &Entity<ContainersView>, vcx: &mut VisualTestContext) -> (usize, usize, bool) {
    vcx.update(|_, cx| {
        let p = &c.read(cx).logs;
        (
            p.shown.len(),
            p.list.logical_scroll_top().item_ix,
            p.at_end(),
        )
    })
}

/// Whether row `ix` of the container's list is drawn inside the list's viewport.
fn row_in_view(c: &Entity<ContainersView>, ix: usize, vcx: &mut VisualTestContext) -> bool {
    vcx.update(|_, cx| {
        let l = &c.read(cx).logs.list;
        let view = l.viewport_bounds();
        l.bounds_for_item(ix)
            .is_some_and(|b| b.top() >= view.top() - px(1.) && b.bottom() <= view.bottom() + px(1.))
    })
}

/// The log read again with `more` lines at its end, as a fresh read brings them.
fn more_lines(c: &Entity<ContainersView>, more: usize, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        c.update(cx, |v, cx| {
            if let Some((_, read)) = &mut v.log {
                for i in 0..more {
                    read.lines.push(format!(
                        "2026-10-11T14:05:{i:02}.000000000Z GET /late/{i} 200"
                    ));
                }
            }
            cx.notify();
        })
    });
    settle(vcx);
}

#[gpui::test]
fn a_containers_toolbar_and_head_stay_put_while_its_lines_scroll(cx: &mut TestAppContext) {
    let (_src, c, vcx) = container_logs(cx);
    let (n, _, at_end) = place(&c, vcx);
    assert_eq!(n, doze_desk::containers::fixtures::long_log::LINES);
    assert!(at_end, "the tab opens at the newest line");
    assert!(row_in_view(&c, n - 1, vcx), "the newest line in view");
    let (bar, crumb, tabs) = (
        bounds(TOOLBAR, vcx),
        bounds("ct-crumb-list", vcx),
        bounds("ct-sleep", vcx),
    );
    let at = among_lines(vcx);
    wheel(at, 2_000., vcx);
    let (_, top, at_end) = place(&c, vcx);
    assert!(!at_end && top < n - 40, "the lines scrolled up: top {top}");
    assert_eq!(bounds(TOOLBAR, vcx), bar, "the toolbar moved");
    assert_eq!(bounds("ct-crumb-list", vcx), crumb, "the head moved");
    assert_eq!(bounds("ct-sleep", vcx), tabs, "Sleep now moved");
    wheel(at, -700., vcx);
    assert_eq!(
        bounds(TOOLBAR, vcx),
        bar,
        "the toolbar moved scrolling down"
    );
}

#[gpui::test]
fn a_containers_log_follows_its_end_and_jumps_back_to_it(cx: &mut TestAppContext) {
    let (_src, c, vcx) = container_logs(cx);
    assert!(
        vcx.debug_bounds(JUMP).is_none(),
        "a way back while at the end"
    );
    // At the end, a fresh read with more lines keeps the newest in view.
    more_lines(&c, 3, vcx);
    let (n, _, at_end) = place(&c, vcx);
    assert!(at_end && row_in_view(&c, n - 1, vcx), "the end followed");
    // Scrolled up, the place holds when lines arrive, and the way back shows.
    let at = among_lines(vcx);
    wheel(at, 1_500., vcx);
    let (_, top, at_end) = place(&c, vcx);
    assert!(!at_end);
    more_lines(&c, 2, vcx);
    let (n, kept, _) = place(&c, vcx);
    assert_eq!(kept, top, "the place moved when lines arrived");
    assert!(!row_in_view(&c, n - 1, vcx));
    let jump = bounds(JUMP, vcx);
    vcx.simulate_click(jump.center(), Modifiers::none());
    settle(vcx);
    let (_, _, at_end) = place(&c, vcx);
    assert!(
        at_end && row_in_view(&c, n - 1, vcx),
        "jumped to the newest line"
    );
    assert!(
        vcx.debug_bounds(JUMP).is_none(),
        "the way back stays after it"
    );
    // Scrolling back down to the end by hand follows again too.
    wheel(at, 900., vcx);
    assert!(!place(&c, vcx).2);
    wheel(at, -5_000., vcx);
    assert!(place(&c, vcx).2, "back at the end by hand");
}

#[gpui::test]
fn what_a_containers_find_finds_is_in_view_under_the_toolbar(cx: &mut TestAppContext) {
    let (_src, c, vcx) = container_logs(cx);
    let bar = bounds(TOOLBAR, vcx);
    let at = among_lines(vcx);
    for _ in 0..40 {
        if place(&c, vcx).1 == 0 {
            break;
        }
        wheel(at, 2_000., vcx);
    }
    assert_eq!(place(&c, vcx).1, 0, "at the oldest line");
    let input = vcx.update(|_, cx| c.read(cx).logs.find.clone().unwrap());
    vcx.update(|window, cx| {
        input.update(cx, |i, cx| i.set_value("timed out", window, cx));
    });
    settle(vcx);
    let (n, _, _) = place(&c, vcx);
    let errors = (0..doze_desk::containers::fixtures::long_log::LINES)
        .filter(|i| i % 97 == 41)
        .count();
    assert_eq!(n, errors, "the lines with the words");
    assert!(row_in_view(&c, n - 1, vcx), "the newest match is in view");
    // Words that keep most lines: the newest of them in view all the same, the toolbar where it was.
    vcx.update(|window, cx| {
        input.update(cx, |i, cx| i.set_value("/api/orders/1", window, cx));
    });
    settle(vcx);
    let (n, _, _) = place(&c, vcx);
    assert!(n > 100, "{n} lines");
    assert!(row_in_view(&c, n - 1, vcx), "the newest match is in view");
    assert_eq!(bounds(TOOLBAR, vcx), bar, "the toolbar moved");
}

pub(super) fn printed(instance: &str, i: usize) -> Frame {
    let line = if i % 40 == 7 {
        format!("ERROR needle {i}")
    } else {
        format!("INFO GET /products/{i} 200")
    };
    Frame {
        topic: "logs".into(),
        log: Some(LogFrame {
            instance: instance.into(),
            line,
            stream: "o".into(),
            run: 1,
            time: Timestamp::from_system_time(SystemTime::now()),
        }),
        ..Frame::default()
    }
}

/// An instance's Logs tab, `lines` lines printed into it.
pub(super) fn instance_logs(
    cx: &mut TestAppContext,
    lines: usize,
) -> (
    Source,
    Entity<Root>,
    Entity<LogsView>,
    String,
    &mut VisualTestContext,
) {
    let (src, root, vcx) = window(cx, "market");
    // Live is the stream's acknowledgement; its snapshot of the instances comes after it, on the hub's thread.
    let key = src.first.clone().unwrap();
    let start = Instant::now();
    let name = loop {
        if let Some(i) = src
            .hub
            .stack(&key)
            .and_then(|s| s.instances.first().cloned())
        {
            break i.name;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no instances came"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    vcx.update(|window, cx| root.update(cx, |r, cx| r.open_instance(&name, window, cx)));
    settle(vcx);
    let page = vcx.update(|_, cx| root.read(cx).inside_instance().unwrap());
    vcx.update(|window, cx| page.update(cx, |p, cx| p.set_tab(doze_display::TAB_LOGS, window, cx)));
    settle(vcx);
    let l = vcx.update(|_, cx| root.read(cx).inside_logs(cx).unwrap());
    print((&src, &root, &l), &name, 0..lines, vcx);
    (src, root, l, name, vcx)
}

/// Has the daemon print lines `range`, and waits for the page to take them in: the hub's batches handed to the
/// window as the app's pump does (`reopen_tests::take`), the clock moved past the page's pace.
///
/// The lines go from the fixture daemon over a real socket to the hub's threads, so both waits here are on the wall
/// clock, and both are for a state that must come rather than for time to pass. The first is why this was flaky: the
/// page asked the hub for logs a moment ago, and the hub opens that stream on its own thread; the daemon drops a push
/// that no held stream asked for, so lines pushed before the stream had played its script never came at all (CI,
/// 2026-12-11, and 8 runs in 30 here under load). Once the stream is there nothing on the way drops a line.
pub(super) fn print(
    (src, root, l): (&Source, &Entity<Root>, &Entity<LogsView>),
    name: &str,
    range: std::ops::Range<usize>,
    vcx: &mut VisualTestContext,
) {
    let last = printed(name, range.end - 1).log.unwrap().line;
    assert!(
        src.ready_for(&printed(name, range.start)),
        "the hub never asked the daemon for {name}'s lines"
    );
    for i in range {
        src.push(&printed(name, i));
    }
    let key = vcx.update(|_, cx| l.read(cx).key.clone());
    let start = Instant::now();
    loop {
        take(&src.hub, root, vcx);
        // The socket keeps order: with the last line in the ring, every line before it is there too.
        let came = src
            .hub
            .with_logs(&key, |r| {
                r.of(name).next_back().is_some_and(|x| x.line == last)
            })
            .unwrap_or(false);
        if came && caught_up(l, vcx) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the lines never came"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    settle(vcx);
}

fn drawn(
    l: &Entity<LogsView>,
    vcx: &mut VisualTestContext,
) -> (std::ops::Range<usize>, usize, bool) {
    vcx.update(|_, cx| {
        let v = l.read(cx);
        (v.drawn.clone(), v.index.len(), v.follow)
    })
}

#[gpui::test]
fn an_instances_toolbar_stays_put_its_end_is_followed_and_jumped_back_to(cx: &mut TestAppContext) {
    let (src, root, l, name, vcx) = instance_logs(cx, 400);
    let (rows, n, follow) = drawn(&l, vcx);
    assert!(
        n >= 400 && follow && rows.end == n,
        "at the end: {rows:?} of {n}"
    );
    let bar = bounds(TOOLBAR, vcx);
    let at = among_lines(vcx);
    wheel(at, 3_000., vcx);
    let (rows, n, follow) = drawn(&l, vcx);
    assert!(!follow && rows.end < n, "scrolled up: {rows:?} of {n}");
    assert_eq!(bounds(TOOLBAR, vcx), bar, "the toolbar moved");
    assert!(vcx.debug_bounds(JUMP).is_some(), "no way back to the end");
    // Paused, new lines do not move the place.
    print((&src, &root, &l), &name, n..n + 30, vcx);
    let (kept, n2, _) = drawn(&l, vcx);
    assert_eq!((kept.start, n2), (rows.start, n + 30), "the place moved");
    let jump = bounds(JUMP, vcx);
    vcx.simulate_click(jump.center(), Modifiers::none());
    settle(vcx);
    let (rows, n, follow) = drawn(&l, vcx);
    assert!(
        follow && rows.end == n,
        "jumped to the end: {rows:?} of {n}"
    );
    // Following, new lines keep the end in view.
    print((&src, &root, &l), &name, n..n + 30, vcx);
    let (rows, n, _) = drawn(&l, vcx);
    assert_eq!(rows.end, n, "the end not followed");
    assert_eq!(bounds(TOOLBAR, vcx), bar);
}

#[gpui::test]
fn an_instances_find_scrolls_the_match_into_view_under_the_toolbar(cx: &mut TestAppContext) {
    let (_src, _root, l, _name, vcx) = instance_logs(cx, 400);
    let bar = bounds(TOOLBAR, vcx);
    vcx.update(|window, cx| {
        l.update(cx, |v, cx| {
            v.find = true;
            v.search("needle 7", window, cx);
        })
    });
    settle(vcx);
    // The first hit is the oldest line with the words: far above the end that was in view.
    vcx.update(|_, cx| l.update(cx, |v, cx| v.step_hit(false, cx)));
    settle(vcx);
    let (rows, _, follow) = drawn(&l, vcx);
    let hit = vcx.update(|_, cx| {
        let v = l.read(cx);
        v.index.hit_at(v.hit.unwrap()).unwrap().0
    });
    assert!(!follow);
    assert!(rows.contains(&hit), "hit {hit} not in view: {rows:?}");
    assert_eq!(bounds(TOOLBAR, vcx), bar, "the toolbar moved");
}
