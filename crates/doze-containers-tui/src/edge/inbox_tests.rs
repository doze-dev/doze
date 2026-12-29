#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use crate::msg::Key;

fn lines(id: &str, from: usize, n: usize) -> Msg {
    Msg::LogLines {
        id: id.to_owned(),
        lines: (from..from + n).map(|n| format!("{id} {n}")).collect(),
        skipped: 0,
    }
}

/// What waits of a flood is no more than a log shows, its newest lines, and every line is there or counted.
#[test]
fn a_flood_waits_in_little_room_and_says_what_was_let_go() {
    let (tx, rx) = channel();
    let sent = 40 * KEPT;
    for n in (0..sent).step_by(100) {
        tx.send(lines("api", n, 100)).unwrap();
        tx.send(lines("web", n, 100)).unwrap();
        tx.send(lines("db", n / 100, 1)).unwrap();
    }
    let got = rx.now();
    assert_eq!(got.len(), 3, "one message for each log");
    for msg in got {
        let Msg::LogLines { id, lines, skipped } = msg else {
            panic!("{msg:?}");
        };
        let of_it = if id == "db" { sent / 100 } else { sent };
        assert_eq!(lines.len() + skipped, of_it, "{id}");
        assert!(lines.len() <= 2 * KEPT && lines.len() >= KEPT.min(of_it));
        assert_eq!(*lines.last().unwrap(), format!("{id} {}", of_it - 1));
    }
}

#[test]
fn a_flood_of_long_lines_is_weighed() {
    let (tx, rx) = channel();
    for _ in 0..4000 {
        let lines = vec!["x".repeat(16_000)];
        let id = "api".to_owned();
        tx.send(Msg::LogLines {
            id,
            lines,
            skipped: 0,
        })
        .unwrap();
    }
    let Some(Msg::LogLines { lines, skipped, .. }) = rx.now().pop() else {
        panic!();
    };
    assert!(lines.iter().map(String::len).sum::<usize>() <= 2 * WEIGHT);
    assert_eq!(lines.len() + skipped, 4000);
}

/// A key is first in what is taken, and is not waited for behind the pace of a flood.
#[test]
fn a_key_is_taken_before_what_came_earlier() {
    let (tx, rx) = channel();
    tx.send(lines("api", 0, 5)).unwrap();
    tx.send(Msg::Key(Key::Char('q'))).unwrap();
    let asked = Instant::now();
    let got = rx.wait(
        Duration::from_secs(9),
        Instant::now() + Duration::from_secs(9),
    );
    assert!(asked.elapsed() < Duration::from_secs(1));
    assert_eq!(got.first(), Some(&Msg::Key(Key::Char('q'))));
    assert_eq!(got.len(), 2);
}

/// A log that is read again: what was read before the beginning does not run into what comes after it.
#[test]
fn the_beginning_of_a_log_stays_between_its_lines() {
    let (tx, rx) = channel();
    tx.send(lines("api", 0, 1)).unwrap();
    tx.send(Msg::LogBegins { id: "api".into() }).unwrap();
    tx.send(lines("api", 1, 1)).unwrap();
    assert_eq!(rx.now().len(), 3);
}

#[test]
fn lines_alone_wait_for_the_next_frame_and_nothing_is_given_when_nothing_comes() {
    let (tx, rx) = channel();
    let drawn = Instant::now();
    assert!(rx.wait(Duration::from_millis(10), drawn).is_empty());
    let drawn = Instant::now();
    tx.send(lines("api", 0, 1)).unwrap();
    assert_eq!(rx.wait(Duration::from_secs(9), drawn).len(), 1);
    assert!(drawn.elapsed() >= PACE);
    drop(rx);
    assert!(tx.send(Msg::Tick).is_err());
}
