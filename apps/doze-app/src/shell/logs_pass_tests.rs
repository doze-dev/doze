//! A question asked of a long log (`crate::logs`, its `pass`): the keys rest before it is read, a newer question ends
//! the read under way, the hub is free between two steps, and the lines that come meanwhile are all there once.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};

use super::logs_sticky_tests::{instance_logs, print};
use super::reopen_tests::caught_up;
use crate::logs::list::nothing;
use crate::logs::{LogsMode, LogsView};

/// More than two steps of a read.
const LINES: usize = 9_000;

/// Lets `ms` milliseconds pass, each on its own: a read rests for one between two steps.
fn ms(vcx: &mut VisualTestContext, ms: u64) {
    for _ in 0..ms {
        vcx.executor().advance_clock(Duration::from_millis(1));
        vcx.run_until_parked();
    }
}

/// Types `keys` into the filter box.
fn type_in(l: &Entity<LogsView>, keys: &str, vcx: &mut VisualTestContext) {
    let input = vcx.update(|_, cx| l.read(cx).input.clone().unwrap());
    vcx.update(|window, cx| input.update(cx, |i, cx| i.focus(window, cx)));
    vcx.simulate_input(keys);
}

/// What the lines shown were chosen by, and how many they are.
fn shows(l: &Entity<LogsView>, vcx: &mut VisualTestContext) -> (String, usize) {
    vcx.update(|_, cx| {
        let v = l.read(cx);
        let by = match &v.index.query().filter {
            doze_desk::page::filter::Filter::Match { re, .. } => re.as_str().to_owned(),
            _ => String::new(),
        };
        (by, v.index.len())
    })
}

#[gpui::test]
fn a_long_log_is_read_once_the_keys_rest(cx: &mut TestAppContext) {
    let (src, root, l, name, vcx) = instance_logs(cx, LINES);
    let (_, all) = shows(&l, vcx);
    assert!(all >= LINES);
    // Each key within the wait of the one before: the lines stay as they are until the last has rested.
    for keys in ["n", "e", "e", "dle"] {
        type_in(&l, keys, vcx);
        ms(vcx, 60);
        assert_eq!(shows(&l, vcx), (String::new(), all), "after {keys:?}");
    }
    let typed = vcx.update(|_, cx| l.read(cx).filter_text.clone());
    assert_eq!(typed, "needle");
    // The read is under way, and lines come: the lines before stay, and take them in.
    ms(vcx, 40);
    assert_eq!(shows(&l, vcx).0, "");
    print_only(&src, &name, LINES..LINES + 80, vcx);
    ms(vcx, 50);
    assert_eq!(shows(&l, vcx), ("needle".to_owned(), LINES / 40 + 2));
    assert!(caught_up(&l, vcx), "a line lost, or shown twice");
    print((&src, &root, &l), &name, LINES + 80..LINES + 120, vcx);
    assert_eq!(shows(&l, vcx).1, LINES / 40 + 3);
}

/// Has the daemon print lines and waits for the hub's ring to hold them; the window hears nothing of it.
fn print_only(
    src: &crate::source::Source,
    name: &str,
    range: std::ops::Range<usize>,
    vcx: &mut VisualTestContext,
) {
    let last = range.end - 1;
    for i in range {
        src.push(&super::logs_sticky_tests::printed(name, i));
    }
    let key = src.first.clone().unwrap();
    let start = std::time::Instant::now();
    while !src
        .hub
        .with_logs(&key, |r| {
            r.of(name)
                .next_back()
                .is_some_and(|x| x.line.ends_with(&format!("{last} 200")))
        })
        .unwrap()
    {
        assert!(start.elapsed() < Duration::from_secs(10), "never came");
        std::thread::sleep(Duration::from_millis(2));
    }
    vcx.run_until_parked();
}

#[gpui::test]
fn a_newer_question_ends_the_read_before_it_and_a_step_to_a_hit_waits_for_the_hits(
    cx: &mut TestAppContext,
) {
    let (_src, _root, l, _name, vcx) = instance_logs(cx, LINES);
    // A level asked for is read at once; another one asked for while that is read takes its place.
    vcx.update(|_, cx| l.update(cx, |v, cx| v.set_level(3, cx)));
    vcx.run_until_parked();
    vcx.update(|_, cx| l.update(cx, |v, cx| v.set_level(0, cx)));
    ms(vcx, 50);
    let level = vcx.update(|_, cx| l.read(cx).index.query().level);
    assert_eq!((level, shows(&l, vcx).1 >= LINES), (0, true));
    // Enter in find mode before the hits are in: the first of them, once they are.
    vcx.update(|_, cx| l.update(cx, |v, _| v.find = true));
    type_in(&l, "needle", vcx);
    vcx.update(|_, cx| l.update(cx, |v, cx| v.step_hit(false, cx)));
    assert_eq!(vcx.update(|_, cx| l.read(cx).hit), None);
    ms(vcx, 101);
    ms(vcx, 50);
    let (hit, is) = vcx.update(|_, cx| {
        let v = l.read(cx);
        (v.hit, v.hit.is_some_and(|h| v.index.is_hit(h.0)))
    });
    assert!(is && hit.is_some_and(|h| h.1 == 0), "{hit:?}");
}

/// A page that opens on a long log has no lines yet because nobody has read it: it never says that there are none.
#[gpui::test]
fn a_long_log_that_is_not_read_yet_is_not_said_to_be_empty(cx: &mut TestAppContext) {
    let (src, _root, _l, name, vcx) = instance_logs(cx, 3 * LINES);
    let key = src.first.clone().unwrap();
    let new = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let (hub, key) = (src.hub.clone(), key.clone());
            cx.new(|cx| LogsView::new(hub, key, &name, LogsMode::Tab, cx))
        })
    };
    let said = |l: &Entity<LogsView>, vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| (l.read(cx).index.len(), nothing(l.read(cx))))
    };
    let l = new(vcx);
    assert_eq!(said(&l, vcx), (0, ""));
    // Its read starts again and again: after a moment the page says that it reads.
    for i in 0..210 {
        let level = (i % 2) as u8;
        vcx.update(|_, cx| {
            l.update(cx, |l, cx| {
                l.level = level;
                l.rebuild(cx)
            })
        });
        vcx.executor().advance_clock(Duration::from_millis(1));
    }
    assert_eq!(said(&l, vcx), (0, "reading…"));
    ms(vcx, 20);
    assert!(said(&l, vcx).0 >= LINES);
    // Read, and nothing matches; the question after it is not answered by that.
    vcx.update(|_, cx| {
        l.update(cx, |l, cx| {
            l.filter_text = "no such words".into();
            l.rebuild(cx)
        })
    });
    ms(vcx, 20);
    assert_eq!(
        said(&l, vcx),
        (0, "no line matches · fewer filters show more")
    );
    vcx.update(|_, cx| {
        l.update(cx, |l, cx| {
            l.filter_text = String::new();
            l.rebuild(cx)
        })
    });
    assert_eq!(
        said(&l, vcx),
        (0, "no line matches · fewer filters show more")
    );
    ms(vcx, 20);
    assert!(said(&l, vcx).0 >= LINES);
}

/// The lines picked, as they read.
fn picked(l: &Entity<LogsView>, vcx: &mut VisualTestContext) -> Vec<String> {
    vcx.update(|_, cx| {
        let v = l.read(cx);
        let Some((a, b)) = v.picked else {
            return Vec::new();
        };
        let (a, b) = (v.index.row_of(a.min(b)), v.index.row_of(a.max(b)));
        let rows = a.unwrap()..b.unwrap() + 1;
        let lines = v
            .hub
            .with_logs(&v.key, |r| v.index.rows(r, rows, v.now, v.zone));
        lines.unwrap().into_iter().map(|l| l.text).collect()
    })
}

/// Types `words` in place of the filter, picks the rows `from` to `to` of the lines still there 20 ms later, and has
/// the pass end. What was picked, before and after.
fn picked_in_a_pass(
    l: &Entity<LogsView>,
    words: &str,
    (from, to): (usize, usize),
    vcx: &mut VisualTestContext,
) -> (Vec<String>, Vec<String>) {
    let input = vcx.update(|_, cx| l.read(cx).input.clone().unwrap());
    vcx.update(|window, cx| input.update(cx, |i, cx| i.set_value("", window, cx)));
    vcx.update(|_, cx| {
        l.update(cx, |l, cx| {
            l.filter_text = String::new();
            l.rebuild(cx)
        })
    });
    ms(vcx, 150);
    assert!(shows(l, vcx).1 >= LINES);
    type_in(l, words, vcx);
    ms(vcx, 20);
    vcx.update(|_, cx| {
        l.update(cx, |l, cx| {
            l.pick(from, false, cx);
            if to != from {
                l.pick(to, true, cx);
            }
        })
    });
    let before = picked(l, vcx);
    ms(vcx, 150);
    assert_eq!(shows(l, vcx).0, words);
    (before, picked(l, vcx))
}

/// A line picked while a filter is looked for is that line once it is found, or none when the filter hides it.
#[gpui::test]
fn lines_picked_while_the_log_is_read_stay_the_ones_picked(cx: &mut TestAppContext) {
    let (_src, _root, l, _name, vcx) = instance_logs(cx, LINES);
    let (needles, other) = vcx.update(|_, cx| {
        let v = l.read(cx);
        let all = v
            .hub
            .with_logs(&v.key, |r| v.index.rows(r, 0..v.index.len(), v.now, v.zone))
            .unwrap();
        let is = |l: &doze_desk::page::logs::Line| l.text.contains("needle");
        let needles: Vec<usize> = (0..all.len()).filter(|&i| is(&all[i])).collect();
        (needles, all.iter().position(|l| !is(l)).unwrap())
    });
    let needle = needles[50];
    let (before, after) = picked_in_a_pass(&l, "needle", (needle, needle), vcx);
    assert_eq!((before.len(), &before), (1, &after));
    let (before, after) = picked_in_a_pass(&l, "needle", (other, other), vcx);
    assert_eq!((before.len(), after), (1, Vec::new()));
    // A run of lines, picked from its end up, with three needles in it: those, and the last one picked is still the
    // one a shift-click goes on from.
    let ends = (needles[52] + 3, needles[50] - 3);
    let (before, after) = picked_in_a_pass(&l, "needle", ends, vcx);
    let kept: Vec<String> = before
        .iter()
        .filter(|l| l.contains("needle"))
        .cloned()
        .collect();
    assert_eq!((kept.len(), &kept), (3, &after));
    assert!(vcx.update(|_, cx| l.read(cx).picked.is_some_and(|(a, b)| a > b)));
}
