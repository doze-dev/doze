//! `output.rs` against a model of the engine's log: whatever was asked for, wherever a stream broke, each record of
//! this start is passed on once, in its order, and none of an earlier one.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::output::{Cursor, FIRST, Piece, Reader, Took, Window};
use doze_control::Timestamp;

/// The start under test, in milliseconds.
const START: u64 = 1_766_600_000_123;
const MS: u64 = 1_000_000;

/// A record of the engine's log: its stream, its time (nanoseconds) and its text.
type Record = (u8, u64, String);

/// A time as the engine writes it.
fn stamp(nanos: u64) -> String {
    let said = Timestamp::from_unix_nanos(nanos.into());
    let said = said.as_str().trim_end_matches('Z');
    let (secs, frac) = said.split_once('.').unwrap_or((said, ""));
    format!("{secs}.{frac:0<9}Z")
}

/// The records as the engine sends them.
fn sent(records: &[Record], framed: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for (stream, at, text) in records {
        let body = format!("{} {text}", stamp(*at));
        if framed {
            out.extend_from_slice(&[*stream, 0, 0, 0]);
            out.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
        }
        out.extend_from_slice(body.as_bytes());
    }
    out
}

fn line(at: u64, text: &str) -> Record {
    (1, at, format!("{text}\n"))
}

/// How the log is read: the container has ended or not, how many bytes come at a time, and after how many the stream
/// breaks.
#[derive(Clone, Copy)]
struct Way {
    framed: bool,
    ended: bool,
    by: usize,
    breaks: Option<usize>,
}

const WHOLE: Way = Way {
    framed: true,
    ended: true,
    by: 7,
    breaks: None,
};

/// Reads the log as the follower does: the newest records, and further back until they reach. What is new, and how many
/// records each asking was for.
fn read(log: &[Record], cursor: &mut Cursor, way: &Way) -> (Vec<Piece>, Vec<Option<u64>>) {
    let (mut window, mut new, mut asked) = (Window::new(cursor), Vec::new(), Vec::new());
    loop {
        asked.push(window.asked());
        let n = window
            .asked()
            .map_or(log.len(), |n| usize::try_from(n).unwrap());
        let mut bytes = sent(&log[log.len().saturating_sub(n)..], way.framed);
        bytes.truncate(way.breaks.unwrap_or(usize::MAX));
        let mut reader = Reader::new(way.framed);
        let mut cut = false;
        for got in bytes.chunks(way.by) {
            cut = reader.take(got, false, (cursor, &mut window), &mut new) == Took::Cut;
            if cut {
                break;
            }
        }
        if !cut {
            cut = reader.take(&[], way.ended, (cursor, &mut window), &mut new) == Took::Cut;
        }
        if !cut {
            return (new, asked);
        }
        window = window.further();
    }
}

/// The text of `pieces`, streams told apart.
fn text(pieces: &[Piece]) -> Vec<(u8, String)> {
    let mut out: Vec<(u8, String)> = Vec::new();
    for (stream, text) in pieces {
        let text = String::from_utf8(text.clone()).unwrap();
        match out.last_mut() {
            Some((s, so_far)) if s == stream => so_far.push_str(&text),
            _ => out.push((*stream, text)),
        }
    }
    out
}

fn wanted(records: &[Record]) -> Vec<(u8, String)> {
    let pieces: Vec<Piece> = records
        .iter()
        .map(|(s, _, t)| (*s, t.clone().into_bytes()))
        .collect();
    text(&pieces)
}

/// The rows of the file's rule: what is there when it is asked for, and what is passed on.
#[test]
fn only_the_lines_of_this_start_are_new() {
    let at = START * MS;
    let old = line(at - 1, "ready");
    let own = line(at, "ready");
    let rows: [(&str, Vec<Record>, usize, usize); 5] = [
        (
            "a first start's line, printed at once",
            vec![own.clone()],
            0,
            2,
        ),
        ("an earlier start's ready line", vec![old.clone()], 1, 1),
        ("both", vec![old.clone(), own.clone()], 1, 1),
        ("nothing at all", vec![], 0, 1),
        ("two lines of one time", vec![old, own.clone(), own], 1, 1),
    ];
    for (what, log, from, askings) in rows {
        let mut cursor = Cursor::at_start(START, false);
        let (new, asked) = read(&log, &mut cursor, &WHOLE);
        assert_eq!(text(&new), wanted(&log[from..]), "{what}");
        assert_eq!(asked.len(), askings, "{what}");
        let (again, _) = read(&log, &mut cursor, &WHOLE);
        assert_eq!(again, [], "{what}: twice");
    }
}

/// A long log is not read for a wake; a start that printed more than was asked for is read back to its beginning.
#[test]
fn a_long_log_is_read_as_far_back_as_the_start() {
    let first = usize::try_from(FIRST).unwrap();
    for (own, askings) in [(3, 1), (first - 1, 1), (first, 2), (first * 8, 3)] {
        let mut log: Vec<Record> = (0..100_000)
            .map(|i| line(START * MS - 200_000 + i, "old"))
            .collect();
        let from = log.len();
        log.extend((0..own).map(|i| line(START * MS + i as u64, &format!("own {i}"))));
        let mut cursor = Cursor::at_start(START, false);
        let (new, asked) = read(&log, &mut cursor, &Way { by: 4096, ..WHOLE });
        assert_eq!(text(&new), wanted(&log[from..]), "{own}");
        assert_eq!(asked.len(), askings, "{own}");
        assert!(asked.iter().all(Option::is_some), "never the whole log");
    }
}

/// More lines of one time than are asked for at first: how many of them were passed on still counts.
#[test]
fn lines_of_one_time_are_counted_beyond_the_first_asking() {
    let log = vec![line(START * MS, "same"); 400];
    let mut cursor = Cursor::at_start(START, false);
    let (new, _) = read(&log[..300], &mut cursor, &WHOLE);
    assert_eq!(text(&new), wanted(&log[..300]));
    let (new, _) = read(&log, &mut cursor, &WHOLE);
    assert_eq!(text(&new), wanted(&log[300..]));
}

/// One that ran already is not asked for all it printed since.
#[test]
fn a_container_taken_up_shows_its_newest_lines_of_this_start() {
    let mut log = vec![line(START * MS - 1, "old")];
    log.extend((0..50_000).map(|i| line(START * MS + i, &format!("own {i}"))));
    let mut cursor = Cursor::at_start(START, true);
    let (new, asked) = read(&log, &mut cursor, &Way { by: 4096, ..WHOLE });
    assert_eq!(asked, [Some(1024)]);
    assert_eq!(text(&new), wanted(&log[log.len() - 1024..]));
    log.extend((0..3000).map(|i| line((START + 1) * MS + i, "later")));
    let (new, _) = read(&log, &mut cursor, &Way { by: 4096, ..WHOLE });
    assert_eq!(text(&new), wanted(&log[log.len() - 3000..]), "then all");
}

/// Live lines come behind the ones asked for, and are new even from a clock set back.
#[test]
fn what_follows_the_last_line_passed_on_is_new_whatever_its_time() {
    let at = START * MS;
    let mut cursor = Cursor::at_start(START, false);
    let mut log = vec![line(at - 5, "old"), line(at + 9000, "one")];
    assert_eq!(text(&read(&log, &mut cursor, &WHOLE).0), wanted(&log[1..]));
    log.push(line(at - 9000, "from a clock set back"));
    assert_eq!(text(&read(&log, &mut cursor, &WHOLE).0), wanted(&log[2..]));
}

/// The engine threw away the last record passed on: what is left is newer, and passed on.
#[test]
fn a_log_trimmed_meanwhile_loses_no_more() {
    let mut cursor = Cursor::at_start(START, false);
    read(&[line(START * MS, "one")], &mut cursor, &WHOLE);
    let left = [
        line((START + 5) * MS, "five"),
        line((START + 6) * MS, "six"),
    ];
    let (new, _) = read(&left, &mut cursor, &WHOLE);
    assert_eq!(text(&new), wanted(&left));
}

/// With a terminal nothing but its newline ends a record: one without, the last of an earlier run, has the next right
/// behind it, a line longer than a record goes on in the next, and a time the container prints is its own text.
#[test]
fn a_terminals_records_are_found_without_frames() {
    let at = START * MS;
    let long = "x".repeat(16 << 10);
    let log = [
        line(at - 9, "old"),
        (1, at - 5, "$ ".to_owned()),
        line(at, "ready"),
        line(at + 1, &format!("at {} it began", stamp(at + 7))),
        (1, at + 2, long),
        line(at + 2, "end of it"),
        (1, at + 3, "bye".to_owned()),
    ];
    for by in [1, 7, 31, 5000, 1 << 20] {
        let way = Way {
            framed: false,
            by,
            ..WHOLE
        };
        let mut cursor = Cursor::at_start(START, false);
        assert_eq!(
            text(&read(&log, &mut cursor, &way).0),
            wanted(&log[2..]),
            "{by}"
        );
        assert_eq!(read(&log, &mut cursor, &way).0, [], "{by}: twice");
        // While it runs a line that has not ended waits, but not one that is as long as a record.
        let runs = Way {
            ended: false,
            ..way
        };
        let mut cursor = Cursor::at_start(START, false);
        let (new, _) = read(&log[..6], &mut cursor, &runs);
        assert_eq!(text(&new), wanted(&log[2..6]), "{by}: runs");
        assert_eq!(read(&log, &mut cursor, &runs).0, [], "{by}: waits");
        // The next start of the same container, behind a line that never ended.
        let next = [&log[..], &[line(at + 2000 * MS, "ready")]].concat();
        let mut cursor = Cursor::at_start(START + 2000, false);
        assert_eq!(
            text(&read(&next, &mut cursor, &way).0),
            wanted(&next[7..]),
            "{by}: next"
        );
    }
}

/// Splitmix64: the same numbers each run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }
}

/// What a container prints: often several records of one time, and on stdout lines begun before others of stderr and
/// ended after them.
fn printed(random: &mut Random, from: u64, tty: bool) -> Vec<Record> {
    let (mut out, mut at) = (Vec::new(), from);
    for i in 0..random.below(900) {
        at += random.below(3) * random.below(50);
        if tty || random.below(3) > 0 {
            // Said when it ended; its time is when it began.
            let began = out
                .iter()
                .rev()
                .find(|r: &&Record| r.0 == 1)
                .map_or(from, |r| r.1);
            out.push(line(
                began + random.below(at - began + 1),
                &format!("out {i}"),
            ));
        } else {
            out.push((2, at, format!("err {i}\n")));
        }
    }
    out
}

/// Any log, any stream that breaks anywhere, again and again while the container prints.
#[test]
fn each_line_is_passed_on_once_over_streams_that_break() {
    for seed in 0..400 {
        let random = &mut Random(seed);
        let tty = seed % 4 == 0;
        let mut log = printed(random, START * MS - 40_000_000, tty);
        log.retain(|r| r.1 < START * MS);
        let from = log.len();
        log.extend(printed(random, START * MS, tty));
        let (mut cursor, mut new) = (Cursor::at_start(START, false), Vec::new());
        let mut there = from;
        while there < log.len() {
            there += usize::try_from(1 + random.below(600)).unwrap();
            there = there.min(log.len());
            let way = Way {
                framed: !tty,
                ended: false,
                by: 1 + usize::try_from(random.below(3000)).unwrap(),
                breaks: Some(usize::try_from(random.below(60_000)).unwrap()),
            };
            new.extend(read(&log[..there], &mut cursor, &way).0);
        }
        let way = Way {
            framed: !tty,
            by: 999,
            ..WHOLE
        };
        new.extend(read(&log, &mut cursor, &way).0);
        assert!(text(&new) == wanted(&log[from..]), "seed {seed}");
    }
}
