//! A container's log. The stream is the messages it would send; the bytes of a real
//! stream are held by the feed's own tests below.
mod support;

use doze_containers_client::control::{ContainerPhase, EventKind};
use doze_containers_tui::{Cmd, Feed, Msg};
use support::*;

fn lines(id_of: &str, text: &[&str]) -> Msg {
    Msg::LogLines {
        skipped: 0,
        id: id(id_of),
        lines: text.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// As the engine sends them when asked for `timestamps`: RFC 3339 in UTC, then the line.
const API: [&str; 5] = [
    "2026-12-07T11:50:01.535296000Z GET /orders 200 12ms",
    "2026-12-07T11:50:03.100000000Z GET /orders/118 200 9ms",
    "2026-12-07T11:50:09.000000000Z ERROR upstream catalog: connection refused",
    "2026-12-07T11:50:09.400000000Z POST /orders 502 31ms",
    "2026-12-07T11:50:14.000000000Z GET /healthz 200 1ms",
];

/// Board tui-05: logs, following, each line's time in the person's zone (here +05:30) before it.
#[test]
fn board_05_logs() {
    let mut run = Run::opened(awake(), containers());
    run.model.zone = Some(19_800);
    run.keys("l");
    assert_eq!(
        run.asked,
        [Cmd::Logs {
            id: id("shop-api-1"),
            framed: true
        }]
    );
    run.send(lines("shop-api-1", &API));
    // Lines of another container's stream that was on its way are not this log's.
    run.send(lines("happy_kare", &["not mine"]));
    run.assert_screen(
        100,
        "
 dzc › shop-api-1 › logs                                         ● awake · following · 5 lines kept
 17:20:01 GET /orders 200 12ms
 17:20:03 GET /orders/118 200 9ms
 17:20:09 ERROR upstream catalog: connection refused
 17:20:09 POST /orders 502 31ms
 17:20:14 GET /healthz 200 1ms
 ▏

 f follow off  / search  w wrap  s save to file  g G top bottom  ? keys  esc back",
    );
    // Search narrows to the lines with the text and says how many; esc clears it, esc again goes back.
    run.keys("/orders\n");
    let text = run.text(100, 9);
    assert!(
        text.contains("● awake · following · 3 of 5 lines"),
        "{text}"
    );
    assert!(
        !text.contains("healthz") && text.contains(" /orders   n N match  f follow off"),
        "{text}"
    );
    run.keys("\x1b");
    assert!(run.text(100, 9).contains("healthz"));
    // The search looks in what the container wrote, not in the engine's stamp.
    run.keys("/T11\n");
    assert!(
        run.text(100, 9).contains("0 of 5 lines"),
        "{}",
        run.text(100, 9)
    );
    run.keys("\x1b");
    run.keys("s");
    assert_eq!(
        run.asked.last(),
        Some(&Cmd::SaveLog {
            file: "shop-api-1.log".into(),
            lines: API.iter().map(|s| (*s).to_owned()).collect()
        })
    );
    run.send(Msg::Said("saved 5 lines to shop-api-1.log".into()));
    let first = run.text(100, 9).lines().next().unwrap().to_owned();
    assert!(
        first.ends_with("   saved 5 lines to shop-api-1.log"),
        "{first}"
    );
    run.keys("\x1b");
    assert_eq!(run.asked.last(), Some(&Cmd::LogsStop));
    assert!(
        run.text(100, 13).contains("NAME           STATE"),
        "back at the table"
    );
    assert!(run.asked.iter().all(|c| !c.wakes()));
}

/// Board tui-05, a window smaller than the log: the end stays in sight while following; reading further up stops
/// the following and holds the window still while lines keep coming; long lines are cut, or wrapped on `w`.
#[test]
fn board_05_moving_in_a_log() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l");
    let many: Vec<String> = (1..=30).map(|n| format!("line {n}")).collect();
    run.send(Msg::LogLines {
        skipped: 0,
        id: id("shop-api-1"),
        lines: many,
    });
    let shown = |run: &Run| -> Vec<String> {
        run.text(40, 7)
            .lines()
            .skip(1)
            .take(5)
            .map(|l| l.trim().to_owned())
            .collect()
    };
    assert_eq!(
        shown(&run),
        ["line 27", "line 28", "line 29", "line 30", "▏"]
    );
    run.keys("kk");
    assert_eq!(
        shown(&run),
        ["line 24", "line 25", "line 26", "line 27", "line 28"]
    );
    assert!(run.text(100, 7).contains("paused · 30 lines kept"));
    run.send(lines("shop-api-1", &["line 31", "line 32"]));
    assert_eq!(
        shown(&run)[4],
        "line 28",
        "new lines do not move what is being read"
    );
    run.keys("g");
    assert_eq!(shown(&run)[0], "line 1");
    // The end follows again.
    run.keys("G");
    assert_eq!(
        shown(&run),
        ["line 29", "line 30", "line 31", "line 32", "▏"]
    );
    let long = "x".repeat(50) + "END";
    run.send(Msg::LogLines {
        skipped: 0,
        id: id("shop-api-1"),
        lines: vec![long],
    });
    assert!(
        !run.text(40, 7).contains("END"),
        "cut at the window's edge, never wrapped by itself"
    );
    run.keys("w");
    assert_eq!(shown(&run)[2..4], ["x".repeat(38), "x".repeat(12) + "END"]);
    // Only the last 2,000 lines are kept.
    let flood: Vec<String> = (0..2500).map(|n| format!("f{n}")).collect();
    run.send(Msg::LogLines {
        skipped: 0,
        id: id("shop-api-1"),
        lines: flood,
    });
    assert!(run.text(100, 7).contains("following · 2,000 lines kept"));
}

/// Board tui-05's note: a sleeping container's kept log is read without waking anything; following it waits for
/// a wake someone else causes, and reads again when the container runs.
#[test]
fn board_05_a_sleeping_containers_log_wakes_nothing() {
    let mut run = Run::opened(asleep(), vec![db(125 * MIN)]);
    run.keys("l");
    assert_eq!(
        run.asked,
        [Cmd::Logs {
            id: id("shop-db-1"),
            framed: true
        }]
    );
    run.send(lines(
        "shop-db-1",
        &["database system is ready to accept connections"],
    ));
    // The engine ends the stream of a container that sleeps.
    run.send(Msg::LogEnded {
        id: id("shop-db-1"),
    });
    run.assert_screen(
        100,
        "
 dzc › shop-db-1 › logs                     · asleep · new lines appear when it wakes · 1 line kept
 database system is ready to accept connections
 ▏

 f follow off  / search  w wrap  s save to file  g G top bottom  ? keys  esc back",
    );
    run.after(60_000).after(60_000);
    assert_eq!(run.asked.len(), 1, "waiting asks for nothing");
    // Something else wakes it (a connection): its event is followed by reading again.
    let mut up = db(0);
    up.phase = ContainerPhase::Waking;
    run.send(event(EventKind::Container(Box::new(up.clone()))));
    assert_eq!(run.asked.len(), 1);
    up.phase = ContainerPhase::Running;
    run.send(event(EventKind::Container(Box::new(up))));
    assert_eq!(run.asked.len(), 2);
    assert_eq!(run.asked[1], run.asked[0]);
    assert!(run.asked.iter().all(|c| !c.wakes()));
    assert!(
        run.text(100, 5)
            .contains("● awake · following · 0 lines kept"),
        "{}",
        run.text(100, 5)
    );
}

/// The stream's bytes: Docker's frames from a container without a terminal, split anywhere; raw bytes otherwise.
#[test]
fn the_feed_turns_a_streams_bytes_into_lines() {
    let frame = |stream: u8, text: &str| -> Vec<u8> {
        let mut f = vec![stream, 0, 0, 0];
        f.extend_from_slice(&u32::try_from(text.len()).unwrap().to_be_bytes());
        f.extend_from_slice(text.as_bytes());
        f
    };
    let mut bytes = frame(1, "GET /orders 200\npart");
    bytes.extend(frame(2, "ial \x1b[31mERROR\x1b[0m\n"));
    let whole = Feed::new(true).push(&bytes);
    assert_eq!(whole, ["GET /orders 200", "partial ERROR"]);
    // Byte by byte, the same lines.
    let mut feed = Feed::new(true);
    let dripped: Vec<String> = bytes.iter().flat_map(|b| feed.push(&[*b])).collect();
    assert_eq!(dripped, whole);
    // A terminal's bytes are taken as they are.
    assert_eq!(Feed::new(false).push(b"one\r\ntwo\nthr"), ["one", "two"]);
    // What is not a frame where one should begin is not guessed at: it is read as it is from there on.
    let mut odd = Feed::new(true);
    assert_eq!(
        odd.push(b"plain text, no frames\nmore\n"),
        ["plain text, no frames", "more"]
    );
    assert_eq!(odd.push(b"and on\n"), ["and on"]);
    // Bytes that are not UTF-8 do not stop it.
    assert_eq!(Feed::new(false).push(b"caf\xff\n"), ["caf\u{fffd}"]);
}

/// Board tui-06: a shell. The key asks for the terminal to be handed over (the edge does that, and is held by the
/// real binary on a pseudo-terminal); a sleeper's key says it wakes, and a stopped container has no such key.
#[test]
fn board_06_a_shell_is_a_key_that_says_when_it_wakes() {
    let mut run = Run::opened(awake(), containers());
    assert!(
        run.text(100, 13)
            .contains(" l logs  s shell  d details  z sleep  x stop  / filter")
    );
    run.keys("s");
    assert_eq!(run.asked, [Cmd::Shell(id("shop-api-1"))]);
    run.keys("j");
    assert!(run.text(100, 13).contains(" s shell (wakes it)  "));
    run.keys("s");
    assert_eq!(run.asked[1], Cmd::Shell(id("shop-db-1")));
    assert!(
        run.asked[1].wakes(),
        "a shell in a sleeper wakes it: it counts as a waking command"
    );
    run.asked.clear();
    run.keys("jjs");
    assert_eq!(run.model.selected, Some(id("build-tmp")));
    assert!(run.asked.is_empty() && !run.text(100, 13).contains("s shell"));
    // What could not be done is said in the view once it is back.
    run.send(Msg::Refused("build-tmp has no sh to open".into()));
    assert!(
        run.text(100, 13)
            .contains("\n build-tmp has no sh to open\n")
    );
}

/// A zone that is not known says the times in UTC, marked so; a line the engine did not stamp has no time.
#[test]
fn board_05_a_zone_not_known_says_utc() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l");
    run.send(lines("shop-api-1", &[API[0], "no stamp here"]));
    let text = run.text(100, 9);
    assert!(
        text.contains("\n 11:50:01Z GET /orders 200 12ms\n"),
        "{text}"
    );
    assert!(text.contains("\n no stamp here\n"), "{text}");
}

/// `n` and `N` step through the matches with the lines around each in sight; esc goes back to the matches alone.
#[test]
fn a_search_steps_from_match_to_match_among_all_the_lines() {
    let mut run = Run::opened(awake(), containers());
    run.model.size = Some((100, 12));
    run.keys("l");
    let said: Vec<String> = (0..40)
        .map(|n| {
            let what = if n % 10 == 0 { "ERROR" } else { "ok" };
            format!("2026-10-12T17:20:{n:02}Z line {n:02} {what}")
        })
        .collect();
    let said: Vec<&str> = said.iter().map(String::as_str).collect();
    run.send(lines("shop-api-1", &said));
    run.keys("/error\n");
    assert!(!run.text(100, 12).contains("line 29 ok"), "only matches");
    run.keys("n");
    let text = run.text(100, 12);
    assert!(text.contains("match 4 of 4"), "{text}");
    assert!(
        text.contains("›17:20:30") && text.contains("line 30 ERROR"),
        "{text}"
    );
    assert!(!text.contains('…'), "the keys fit, none cut: {text}");
    assert!(
        text.contains("line 29 ok") && text.contains("line 31 ok"),
        "{text}"
    );
    run.keys("nnn");
    assert!(run.text(100, 12).contains("match 1 of 4"));
    run.keys("n");
    assert!(run.text(100, 12).contains("no older match"));
    run.keys("N");
    assert!(run.text(100, 12).contains("match 2 of 4"));
    // New lines leave the place read where it is.
    let before = run.text(100, 12);
    run.send(lines("shop-api-1", &["2026-10-12T17:21:00Z later"]));
    assert_eq!(run.text(100, 12).lines().nth(5), before.lines().nth(5));
    run.keys("\x1b");
    let alone = run.text(100, 12);
    assert!(
        alone.contains("4 of 41 lines") && !alone.contains("line 29 ok"),
        "{alone}"
    );
    run.keys("/\x1b");
    run.keys("/nothing like this\nn");
    assert!(run.text(100, 12).contains("nothing matches"));
}

fn numbered(from: usize, to: usize) -> Msg {
    let lines = (from..=to).map(|n| format!("line {n}")).collect();
    let id = id("shop-api-1");
    Msg::LogLines {
        skipped: 0,
        id,
        lines,
    }
}

/// A paused log stays on what is read however much is written meanwhile, says how much that was, holds no more than
/// twice what it keeps, and says so when lines had to be let go.
#[test]
fn a_paused_log_stays_where_it_is_while_its_container_writes_fast() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l");
    run.send(numbered(1, 2000));
    let body = |run: &Run, h: u16| -> Vec<String> {
        let text = run.text(80, h);
        text.lines().skip(1).take(4).map(str::to_owned).collect()
    };
    run.keys("kkk");
    let read = body(&run, 24);
    run.send(numbered(2001, 2003));
    for (w, h, said) in [
        (60, 20, "paused · 3 new"),
        (80, 24, "● awake · paused · 3 new lines"),
        (120, 40, "● awake · paused · 3 new lines"),
    ] {
        let first = run.text(w, h).lines().next().unwrap().to_owned();
        assert!(first.contains(said), "{first}");
    }
    for n in 0..20 {
        run.send(numbered(2004 + n * 500, 2503 + n * 500));
        assert_eq!(body(&run, 24), read, "after {n}");
    }
    let logs = run.model.logs.as_ref().unwrap();
    assert_eq!(logs.lines.len(), 4000, "bounded");
    let wide = run.text(120, 24);
    let said = "● awake · paused · 10,003 new lines, the first 2,000 kept below";
    assert!(wide.contains(said), "{wide}");
    // Followed again: read again from its kept end, and what was let go is said.
    let asked = run.asked.len();
    run.keys("G");
    assert!(matches!(run.asked[asked..], [Cmd::Logs { .. }]));
    let id = id("shop-api-1");
    run.send(Msg::LogBegins { id });
    run.send(numbered(10_004, 12_003));
    let end = run.text(120, 24);
    assert!(end.contains("line 12003\n"), "{end}");
    let gone = "10,003 lines came meanwhile: the newest 2,000 are kept, older ones were let go";
    assert!(end.contains(gone), "{end}");
    assert_eq!(run.model.logs.as_ref().unwrap().lines.len(), 2000);
}

/// A pause that everything fitted in is over without a second reading.
#[test]
fn a_short_pause_ends_with_what_is_here() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l");
    run.send(numbered(1, 100));
    run.keys("f");
    run.send(numbered(101, 105));
    let asked = run.asked.len();
    run.keys("f");
    assert_eq!(run.asked.len(), asked);
    let end = run.text(120, 24);
    assert!(end.contains("line 105\n") && end.contains("following · 105 lines kept"));
    // Its container slept and woke while it was paused: what it wrote since is read when it is followed.
    let id = id("shop-api-1");
    run.keys("f");
    run.send(Msg::LogEnded { id: id.clone() });
    let api = containers().into_iter().find(|c| c.id == id).unwrap();
    run.send(event(EventKind::Container(Box::new(api))));
    assert_eq!(run.asked.len(), asked, "{:?}", run.asked);
    run.keys("f");
    assert!(matches!(run.asked[asked..], [Cmd::Logs { .. }]));
}

/// Lines that came faster than they can be drawn are let go before they get here: the log says how many, and one that
/// is paused keeps nothing after them, for it would stand where they belong.
#[test]
fn lines_that_came_too_fast_are_counted() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l");
    let fast = |text: &[&str], skipped| match lines("shop-api-1", text) {
        Msg::LogLines { id, lines, .. } => Msg::LogLines { id, lines, skipped },
        other => other,
    };
    run.send(fast(&["one", "two"], 0));
    assert!(!run.text(100, 9).contains("too fast"));
    run.send(fast(&["three"], 1_204_331));
    let text = run.text(100, 9);
    assert!(
        text.contains("following · 3 lines kept · 1,204,331 too fast to show"),
        "{text}"
    );
    run.keys("f");
    run.send(fast(&["four"], 0));
    run.send(fast(&["nine"], 4));
    let text = run.text(100, 9);
    assert!(text.contains("paused · 6 new lines"), "{text}");
    assert!(text.contains("four") && !text.contains("nine"), "{text}");
    // Following again reads the log anew, and what was let go before is of the reading before.
    assert!(run.text(60, 9).contains("paused"));
}

/// A few very long lines are as bad as many: what is kept has a limit in bytes too, followed and paused.
#[test]
fn what_is_kept_of_a_log_of_long_lines_has_a_limit() {
    let mut run = Run::opened(awake(), world());
    run.keys("gl");
    let long = "x".repeat(30 << 10);
    let weight = |run: &Run| {
        let logs = run.model.logs.as_ref().unwrap();
        logs.lines.iter().map(String::len).sum::<usize>()
    };
    for (key, most) in [("", 8 << 20), ("k", 17 << 20)] {
        run.keys(key);
        for _ in 0..20 {
            run.send(lines("shop-api-1", &[long.as_str(); 100]));
        }
        let kept = weight(&run);
        assert!((7 << 20..=most).contains(&kept), "{key:?}: {kept}");
    }
}
