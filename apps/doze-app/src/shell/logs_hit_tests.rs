//! The hit stepped to in find mode while the log goes on: it stays the line it was, and its place among the hits is
//! counted in the hits there are.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use doze_desk::LogRing;
use doze_desk::page::logindex::LogIndex;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::logs_sticky_tests::{instance_logs, printed};
use super::reopen_tests::take;
use crate::logs::LogsView;
use crate::shell::Root;

/// Whether the page's first and last lines are the ring's: a full ring holds as many lines as before when some have gone.
fn has_the_ring(l: &Entity<LogsView>, vcx: &mut VisualTestContext) -> bool {
    vcx.update(|_, cx| {
        let v = l.read(cx);
        let mut fresh = LogIndex::new(v.index.query().clone());
        let ends = |i: &LogIndex, r: &LogRing| (i.name(r, 0), i.name(r, i.len() - 1), i.len());
        v.hub
            .with_logs(&v.key, |r| {
                fresh.update(r, &[]);
                ends(&fresh, r) == ends(&v.index, r)
            })
            .unwrap()
    })
}

/// Has the daemon print `n` lines of 100 KB that start with `words`, and the page take them in.
fn print_long(
    (src, root, l): (&crate::source::Source, &Entity<Root>, &Entity<LogsView>),
    (name, words): (&str, &str),
    n: usize,
    vcx: &mut VisualTestContext,
) {
    let key = src.first.clone().unwrap();
    let next = |vcx: &mut VisualTestContext| {
        take(&src.hub, root, vcx);
        src.hub.with_logs(&key, |r| r.next_seq()).unwrap()
    };
    let want = next(vcx) + n as u64;
    for _ in 0..n {
        let mut f = printed(name, 0);
        f.log.as_mut().unwrap().line = format!("{words} {}", "x".repeat(100_000));
        src.push(&f);
    }
    let start = Instant::now();
    while next(vcx) < want || !has_the_ring(l, vcx) {
        assert!(start.elapsed() < Duration::from_secs(10), "never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The hit stepped to: the end of its line, and which of how many it is.
fn hit(l: &Entity<LogsView>, vcx: &mut VisualTestContext) -> Option<(String, usize, usize)> {
    vcx.update(|_, cx| {
        let v = l.read(cx);
        let (row, at) = v.index.hit_at(v.hit?)?;
        let lines = v
            .hub
            .with_logs(&v.key, |r| v.index.rows(r, row..row + 1, v.now, v.zone));
        let text = lines?.pop()?.text;
        let end = text.chars().take(20).collect();
        Some((end, at, v.index.hit_count()))
    })
}

#[gpui::test]
fn the_hit_stepped_to_stays_that_line_when_a_full_ring_lets_lines_go(cx: &mut TestAppContext) {
    let (src, root, l, name, vcx) = instance_logs(cx, 1);
    // Just under what a ring keeps, each a hit; then short lines with a needle at 7 and 47.
    let page = (&src, &root, &l);
    print_long(page, (&name, "needle long"), 205, vcx);
    super::logs_sticky_tests::print(page, &name, 0..60, vcx);
    vcx.update(|window, cx| {
        l.update(cx, |v, cx| {
            v.find = true;
            v.search("needle", window, cx);
        })
    });
    let step = |back: bool, vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| l.update(cx, |v, cx| v.step_hit(back, cx)));
        for _ in 0..200 {
            vcx.executor().advance_clock(Duration::from_millis(1));
            vcx.run_until_parked();
        }
    };
    step(true, vcx);
    step(true, vcx);
    assert_eq!(hit(&l, vcx), Some(("needle 7".into(), 205, 207)));
    print_long(page, (&name, "long"), 10, vcx);
    let (text, at, of) = hit(&l, vcx).unwrap();
    assert!(of < 207, "the ring let none go");
    assert_eq!((text.as_str(), at), ("needle 7", of - 2));
    step(false, vcx);
    assert_eq!(hit(&l, vcx), Some(("needle 47".into(), of - 1, of)));
    // Its own line goes: no line is marked, and the next step starts from the first hit there is.
    step(true, vcx);
    print_long(page, (&name, "long needle"), 220, vcx);
    assert_eq!(hit(&l, vcx), None);
    step(false, vcx);
    assert_eq!(hit(&l, vcx).map(|h| h.1), Some(0));
}
