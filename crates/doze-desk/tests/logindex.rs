//! The logs page's index over a ring: kept up line by line it shows what a fresh pass shows, the merged page is in
//! time order however the lines arrive, the counts follow the ring as it lets lines go, and find mode steps through
//! its hits.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]

use doze_control::{LogFrame, Timestamp};
use doze_desk::page::filter;
use doze_desk::page::logindex::{LogIndex, LogQuery};
use doze_desk::page::logread::LineName;
use doze_desk::page::time::Zone;
use doze_desk::{LINES_KEPT, LogRing};
use std::collections::BTreeSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn at(s: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_790_000_000 + s)
}

fn frame(inst: &str, s: u64, line: &str) -> LogFrame {
    LogFrame {
        instance: inst.into(),
        line: line.into(),
        stream: "o".into(),
        run: 1,
        time: Timestamp::from_system_time(at(s)),
    }
}

fn texts(idx: &LogIndex, ring: &LogRing) -> Vec<String> {
    idx.rows(ring, 0..idx.len(), at(10_000), Zone::UTC)
        .into_iter()
        .map(|l| format!("{} {}", l.instance, l.text))
        .collect()
}

#[test]
fn the_merged_page_is_in_time_order_however_lines_arrive() {
    let mut ring = LogRing::new();
    let mut idx = LogIndex::new(LogQuery::default());
    // api's backlog, then db's older one: a reconnect's order.
    for s in [10, 20, 30] {
        ring.push(&frame("api", s, &format!("a{s}")));
    }
    idx.update(&ring, &[]);
    for s in [5, 15, 25, 35] {
        ring.push(&frame("db", s, &format!("d{s}")));
    }
    assert!(idx.update(&ring, &[]));
    assert_eq!(
        texts(&idx, &ring),
        [
            "db d5", "api a10", "db d15", "api a20", "db d25", "api a30", "db d35"
        ]
    );
    assert_eq!(
        idx.instances(),
        ["db", "api"],
        "db's first line is the oldest"
    );
}

#[test]
fn kept_up_line_by_line_it_shows_what_a_fresh_pass_shows() {
    let mut ring = LogRing::new();
    let q = LogQuery {
        level: 1,
        filter: filter::parse("/GET|WARN/"),
        ..LogQuery::default()
    };
    let mut live = LogIndex::new(q.clone());
    for i in 0..3000u64 {
        let inst = ["api", "web", "db"][(i % 3) as usize];
        let line = match i % 7 {
            0 => format!("WARN slow {i}"),
            1 => format!("DEBUG noise {i}"),
            _ => format!("GET /x/{i} 200"),
        };
        ring.push(&frame(inst, i / 3, &line));
        if i % 97 == 0 {
            live.update(&ring, &[]);
        }
    }
    live.update(&ring, &[]);
    let mut fresh = LogIndex::new(q);
    fresh.update(&ring, &[]);
    assert_eq!(texts(&live, &ring), texts(&fresh, &ring));
    assert_eq!(live.counts(), fresh.counts());
    assert_eq!(live.matches(), fresh.matches());
    assert!(texts(&live, &ring).iter().all(|t| !t.contains("noise")));
}

#[test]
fn the_counts_follow_the_ring_as_it_lets_lines_go() {
    let mut ring = LogRing::new();
    let mut idx = LogIndex::new(LogQuery {
        instance: "api".into(),
        ..LogQuery::default()
    });
    let started = Instant::now();
    for i in 0..(LINES_KEPT as u64 + 5_000) {
        let line = if i % 10 == 0 {
            "ERROR boom"
        } else {
            "INFO fine"
        };
        ring.push(&frame("api", i, line));
        if i % 1000 == 0 {
            idx.update(&ring, &[]);
        }
    }
    idx.update(&ring, &[]);
    let took = started.elapsed();
    assert_eq!(ring.len(), LINES_KEPT);
    assert_eq!(idx.len(), LINES_KEPT);
    assert_eq!(idx.counts().iter().sum::<usize>(), LINES_KEPT);
    assert_eq!(idx.counts()[3], LINES_KEPT / 10);
    // The first row is the oldest line held, with its own text.
    let first = idx.rows(&ring, 0..1, at(0), Zone::UTC);
    assert_eq!(first[0].text, "boom");
    // A full pass over the ring, as a change of filter makes.
    let t = Instant::now();
    let mut fresh = LogIndex::new(LogQuery {
        instance: "api".into(),
        filter: filter::parse("/boom/"),
        ..LogQuery::default()
    });
    fresh.update(&ring, &[]);
    eprintln!(
        "105k lines kept up in {took:?}; a 100k pass in {:?}",
        t.elapsed()
    );
    assert_eq!(fresh.len(), LINES_KEPT / 10);
}

#[test]
fn find_mode_keeps_every_line_and_steps_through_the_hits() {
    let mut ring = LogRing::new();
    for (i, l) in ["a", "timeout 1", "b", "c", "timeout 2", "d"]
        .iter()
        .enumerate()
    {
        ring.push(&frame("api", i as u64, l));
    }
    let mut idx = LogIndex::new(LogQuery {
        filter: filter::parse("timeout"),
        find: true,
        ..LogQuery::default()
    });
    idx.update(&ring, &[]);
    assert_eq!((idx.len(), idx.hit_count()), (6, 2));
    assert_eq!(idx.next_hit(None, false), Some((1, 0)));
    assert_eq!(idx.next_hit(Some(1), false), Some((4, 1)));
    assert_eq!(idx.next_hit(Some(4), false), Some((1, 0)), "wraps");
    assert_eq!(idx.next_hit(Some(1), true), Some((4, 1)), "wraps back");
    assert!(idx.is_hit(4) && !idx.is_hit(5));
    // A hit's row, and its place among them.
    assert_eq!(idx.hit_at(idx.name(&ring, 4).unwrap()), Some((4, 1)));
}

/// On the merged page, where a line's place is its time's and doze's events stand between: picked in one index, the same
/// lines are picked in another of the same ring.
#[test]
fn picked_lines_are_the_same_lines_in_another_index() {
    let event = |s: u64| doze_control::Event {
        seq: s,
        time: Timestamp::from_system_time(at(s)),
        kind: "ready".into(),
        instance: format!("e{s}"),
        ..Default::default()
    };
    let mut ring = LogRing::new();
    for s in [10, 20, 30, 40] {
        ring.push(&frame("api", s, &format!("GET /{s}")));
    }
    for s in [5, 15, 25, 35] {
        ring.push(&frame("db", s, &format!("slow {s}")));
    }
    let index = |words: &str, find: bool, events: &[doze_control::Event]| {
        let mut i = LogIndex::new(LogQuery {
            filter: filter::parse(words),
            find,
            ..LogQuery::default()
        });
        i.update(&ring, events);
        i
    };
    // d5 a10 (e12) d15 a20 (e22) d25 a30 d35 a40; the journal has let e12 go since.
    let old = index("", false, &[event(12), event(22)]);
    let row = |i: &LogIndex, has: &str| {
        texts(i, &ring)
            .iter()
            .position(|t| t.contains(has))
            .unwrap()
    };
    let carried = |new: &LogIndex, a: &str, b: &str| {
        let end = |has: &str| old.name(&ring, row(&old, has)).unwrap();
        let rows = new.span(&ring, (end(a), end(b)))?;
        let t = texts(new, &ring);
        Some((t[rows.start].clone(), t[rows.end - 1].clone()))
    };
    let ends = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
    let slow = index("slow", false, &[event(22)]);
    assert_eq!(
        carried(&slow, "slow 15", "slow 15"),
        ends("db slow 15", "db slow 15")
    );
    assert_eq!(carried(&slow, "GET /20", "GET /20"), None, "hidden");
    assert_eq!(
        carried(&slow, "GET /40", "GET /10"),
        ends("db slow 15", "db slow 35")
    );
    // Found, not filtered: every line is there, the hits with a mark.
    let all = index("slow", true, &[event(22)]);
    assert_eq!(
        carried(&all, "slow 15", "GET /30"),
        ends("db slow 15", "api GET /30")
    );
    let e22 = texts(&all, &ring)[row(&all, "e22")].clone();
    assert_eq!(carried(&all, "e22", "e22"), ends(&e22, &e22));
    assert_eq!(carried(&all, "e12", "e12"), None, "let go");
}

/// What an index shows and counts, to compare two of them.
fn said(
    idx: &LogIndex,
    ring: &LogRing,
) -> (Vec<String>, [usize; 4], usize, usize, BTreeSet<String>) {
    (
        texts(idx, ring),
        idx.counts(),
        idx.matches(),
        idx.hit_count(),
        // Their order is of when each first spoke, also in lines gone since: no matter here.
        idx.instances().iter().cloned().collect(),
    )
}

/// A long read lets the ring go between its steps, and the ring takes in lines meanwhile (late ones too) and lets the
/// oldest go. Read to its end and kept up after, it shows what one pass over the ring as it is then shows: no line lost,
/// none twice.
#[test]
fn a_read_in_steps_loses_no_line_that_arrives_meanwhile_and_shows_none_twice() {
    let journal: Vec<doze_control::Event> = (0..5_u64)
        .map(|i| doze_control::Event {
            instance: "api".into(),
            time: Timestamp::from_system_time(at(i * 9_000)),
            ..Default::default()
        })
        .collect();
    let line = |i: u64| match i % 11 {
        0 => format!("WARN slow {i}"),
        1 => format!("{} GET {i}", "x".repeat(400)),
        _ => format!("GET /x/{i} 200"),
    };
    let queries = [
        LogQuery::default(),
        LogQuery {
            filter: filter::parse("slow"),
            find: true,
            ..LogQuery::default()
        },
        LogQuery {
            instance: "web".into(),
            filter: filter::parse("/[05] 200/"),
            ..LogQuery::default()
        },
    ];
    for q in queries {
        let mut ring = LogRing::new();
        for i in 0..LINES_KEPT as u64 {
            ring.push(&frame(["api", "web"][(i % 2) as usize], i, &line(i)));
        }
        let mut idx = LogIndex::new(q.clone());
        let (mut steps, mut next) = (0, LINES_KEPT as u64);
        while idx.read_some(&ring, &journal) {
            steps += 1;
            // Faster than it reads at first, so that the lines it is about to read go from under it.
            for _ in 0..if steps < 4 { 9_000 } else { 300 } {
                let late = if next.is_multiple_of(7) { 50_000 } else { 0 };
                ring.push(&frame("web", next - late, &line(next)));
                next += 1;
            }
        }
        assert!(steps > 20, "{steps} steps");
        idx.update(&ring, &journal);
        let mut whole = LogIndex::new(q);
        whole.update(&ring, &journal);
        let (a, b) = (said(&idx, &ring), said(&whole, &ring));
        assert_eq!((a.1, a.2, a.3, a.4), (b.1, b.2, b.3, b.4));
        let differs = a.0.iter().zip(&b.0).position(|(x, y)| x != y);
        assert_eq!((a.0.len(), differs), (b.0.len(), None));
    }
}

/// A stack's daemon started anew has a ring of its own: nothing of the last one is taken for a line of it.
#[test]
fn another_ring_in_the_stacks_place_is_read_from_its_start() {
    let (mut first, mut second) = (LogRing::new(), LogRing::new());
    for i in 0..50 {
        first.push(&frame("api", i, &format!("old {i}")));
    }
    for i in 0..3 {
        second.push(&frame("api", 100 + i, &format!("new {i}")));
    }
    let mut idx = LogIndex::new(LogQuery::default());
    idx.update(&first, &[]);
    assert!(idx.update(&second, &[]));
    assert_eq!(
        texts(&idx, &second),
        ["api new 0", "api new 1", "api new 2"]
    );
    assert_eq!(idx.counts(), [0, 3, 0, 0]);
}

/// The line of `idx` that reads `has`, held as a page holds the one picked.
fn hold(idx: &LogIndex, ring: &LogRing, has: &str) -> LineName {
    let row = texts(idx, ring).iter().position(|t| t.contains(has));
    idx.name(ring, row.unwrap()).unwrap()
}

/// What is held, as it reads now.
fn held(idx: &LogIndex, ring: &LogRing, name: LineName) -> Vec<String> {
    let rows = idx.span(ring, (name, name)).unwrap_or_default();
    texts(idx, ring).drain(rows).collect()
}

/// On the merged page a daemon sends each instance's backlog in turn: older lines go in above a line picked.
#[test]
fn a_picked_line_stays_the_one_picked_when_older_lines_go_in_above_it() {
    let mut ring = LogRing::new();
    let mut idx = LogIndex::new(LogQuery::default());
    for s in [10, 20, 30] {
        ring.push(&frame("api", s, &format!("a{s}")));
    }
    idx.update(&ring, &[]);
    let picked = hold(&idx, &ring, "a20");
    for s in [5, 15, 25] {
        ring.push(&frame("db", s, &format!("d{s}")));
    }
    idx.update(&ring, &[]);
    assert_eq!(held(&idx, &ring, picked), ["api a20"]);
}

/// A page open for long starts again from the journal kept, without the events that has let go of.
#[test]
fn a_picked_line_stays_the_one_picked_when_the_page_starts_again() {
    let mut ring = LogRing::new();
    ring.push(&frame("api", 3_000, "here"));
    ring.push(&frame("api", 9_000, "there"));
    let mut idx = LogIndex::new(LogQuery::default());
    idx.update(&ring, &[]);
    let (here, mut e, mut most) = (hold(&idx, &ring, "here"), None, 0);
    // 300 events at a time, as many as the journal keeps.
    for from in (1..=6_000_u64).step_by(300) {
        let journal: Vec<doze_control::Event> = (from..from + 300)
            .map(|s| doze_control::Event {
                seq: s,
                time: Timestamp::from_system_time(at(s)),
                instance: format!("e{s}."),
                ..Default::default()
            })
            .collect();
        let before = idx.len();
        idx.update(&ring, &journal);
        most = most.max(before);
        if from == 3_901 {
            e = Some(hold(&idx, &ring, "e4100."));
        }
        if idx.len() < before {
            // Started again: the lines are there, the events of before are not.
            assert_eq!(held(&idx, &ring, here), ["api here"]);
            assert!(held(&idx, &ring, e.unwrap()).is_empty());
            return;
        }
        assert_eq!(held(&idx, &ring, here), ["api here"], "{from}");
    }
    panic!("never started again: {most} lines");
}
