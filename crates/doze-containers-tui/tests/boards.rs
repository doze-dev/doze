//! One snapshot per screen and per frame of a transition. Time is a number the
//! test moves; the engine is the messages it would send.
mod support;

use doze_containers_client::control::EventKind;
use doze_containers_tui::{Cmd, Key, Link, Msg};
use doze_containers_view::fold::Snapshot;
use ratatui_core::style::{Color, Modifier};
use serde_json::json;
use support::*;

/// The first two rows: the header and the line under it.
fn head(run: &Run) -> String {
    run.text(100, 8)
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Board tui-01: the live view.
#[test]
fn board_01_the_live_view() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats()));
    run.assert_screen(
        100,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                0.1.0
 3 awake · 1 asleep · 1 failed     memory 187 MB     disk 14 GB (5.7 GB reclaimable)

     NAME           STATE       MEM       ADDRESS                        LAST WOKE BY
 shop · compose
   ● shop-api-1     awake       60 MB     api.shop.containers.doze:8080  -
   · shop-db-1      asleep      [64 MB]   db.shop.containers.doze:5432   a connection 702 ms
   ● shop-web-1     awake       118 MB    web.shop.containers.doze       -
 on their own
   ✗ build-tmp      exited (1)  -         -                              -
   ● happy_kare     awake       9 MB      localhost:8080                 -

 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  / filter  : go to  ? keys  q quit",
    );
    // Opening read stored state and asked for nothing: looking never wakes the engine.
    assert_eq!(run.asked, []);
    // Nothing moves and nothing counts in seconds. The engine says every other second what the running ones use, and
    // is asked whether it is there when that stops; asleep it has nothing to say until the next whole minute.
    assert_eq!(run.model.tick_after_ms(), 5000);
    let mut quiet = Run::opened(asleep(), Vec::new());
    assert_eq!(quiet.after(MIN).model.tick_after_ms(), 60_000);
}

/// Board tui-01's colours, and the row the keys act on: a band with colour, reversed without.
#[test]
fn board_01_tones_and_the_selected_row() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats())).keys("j");
    assert_eq!(run.model.selected, Some(id("shop-db-1")));
    let plain = run.terminal(100, 13);
    let cell = |t: &ratatui_core::terminal::Terminal<ratatui_core::backend::TestBackend>,
                x: u16,
                y: u16| {
        let c = &t.backend().buffer()[(x, y)];
        (c.symbol().to_owned(), c.fg, c.bg, c.modifier)
    };
    // Without colour the selected row is reversed and nothing else carries a style.
    assert_eq!(
        cell(&plain, 3, 6),
        ("·".into(), Color::Reset, Color::Reset, Modifier::REVERSED)
    );
    assert_eq!(cell(&plain, 99, 6).3, Modifier::REVERSED);
    assert_eq!(
        cell(&plain, 3, 5),
        ("●".into(), Color::Reset, Color::Reset, Modifier::empty())
    );
    run.model.color = true;
    let colour = run.terminal(100, 13);
    assert_eq!(
        cell(&colour, 7, 0),
        (
            "●".into(),
            Color::Indexed(35),
            Color::Reset,
            Modifier::empty()
        )
    );
    assert_eq!(cell(&colour, 3, 5).1, Color::Indexed(35));
    assert_eq!(
        cell(&colour, 20, 5),
        (
            "a".into(),
            Color::Indexed(35),
            Color::Reset,
            Modifier::empty()
        )
    );
    assert_eq!(
        cell(&colour, 3, 6),
        (
            "·".into(),
            Color::Indexed(255),
            Color::Indexed(237),
            Modifier::BOLD
        )
    );
    assert_eq!(
        cell(&colour, 5, 3).1,
        Color::Indexed(245),
        "the titles are quiet"
    );
    assert_eq!(
        (cell(&colour, 3, 9).1, cell(&colour, 3, 9).3),
        (Color::Indexed(203), Modifier::BOLD),
        "a failed row's mark stands out"
    );
    assert_eq!(cell(&colour, 5, 9).3, Modifier::empty(), "and its name");
    assert_eq!(
        cell(&colour, 32, 9).1,
        Color::Indexed(245),
        "not its idle cells"
    );
    assert_eq!(
        cell(&colour, 1, 12).3,
        Modifier::BOLD,
        "a key in the legend is bright"
    );
}

/// Board tui-02: opened while the engine sleeps. The screen is full from stored state; the legend offers waking
/// in words, and nothing that would wake by accident.
#[test]
fn board_02_opened_while_the_engine_sleeps() {
    let mut run = Run::opened(asleep(), vec![db(360 * MIN), tmp(540 * MIN)]);
    run.assert_screen(
        100,
        "
 dzc   · asleep 3h12m · 7.9 MB                                                                0.1.0
 0 awake · 1 asleep · 1 failed     wakes in about 0.4 s on this Mac

     NAME           STATE       MEM       ADDRESS                       LAST WOKE BY
 shop · compose
   · shop-db-1      asleep      [64 MB]   db.shop.containers.doze:5432  a connection 702 ms
 on their own
   ✗ build-tmp      exited (1)  -         -                             -


 w wake the engine  ⏎ wake shop-db-1  l logs  s shell (wakes it)  d details  x stop  ? keys  q quit",
    );
    // An hour of looking, moving and filtering asks the engine for nothing.
    for _ in 0..60 {
        run.after(MIN);
    }
    run.keys("jkgG/db\n\x1b3").send(Msg::Resize);
    assert_eq!(run.asked, []);
    // Only the keys the legend names wake: ⏎ on the sleeper, w for the engine.
    run.keys("\n");
    assert_eq!(run.asked, [Cmd::Start(id("shop-db-1"))]);
    run.keys("w");
    assert_eq!(run.asked.last(), Some(&Cmd::WakeEngine));
    assert!(run.asked.iter().all(Cmd::wakes));
    // ⏎ on a stopped container starts it, as its legend says.
    run.asked.clear();
    run.keys("j\n");
    assert_eq!(
        (run.model.selected.clone(), run.asked.len()),
        (Some(id("build-tmp")), 1)
    );
}

/// The table's five rows, without the header above and the legend below.
fn table(run: &Run) -> String {
    run.text(100, 10)
        .lines()
        .skip(3)
        .take(5)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Board tui-03: waking, frame by frame. Only the header moves: the ring turns, the step word changes, then the
/// measured wake stays for five seconds and the countdown to sleep begins.
#[test]
fn board_03_waking_frame_by_frame() {
    let mut run = Run::opened(asleep(), vec![db(360 * MIN), tmp(540 * MIN)]);
    let still = table(&run);
    run.keys("w");
    assert_eq!(run.asked, [Cmd::WakeEngine]);
    run.asked.clear();
    let waking = |step: &str| {
        engine(json!({"vm": "waking", "running": 0, "step": step, "since_ms": NOW - 192 * MIN}))
    };
    run.send(event(EventKind::Engine(waking("boot"))));
    assert_eq!(
        run.model.tick_after_ms(),
        100,
        "the ring turns ten times a second"
    );
    assert!(
        head(&run).starts_with(" dzc   ◜ waking · boot  "),
        "{}",
        head(&run)
    );
    // The stream says `boot` and not the steps after it: while it wakes, and only then, the step is read with
    // engine.status, which wakes nothing.
    run.after(100).after(110);
    assert_eq!(run.asked, [Cmd::Status, Cmd::Status]);
    assert!(
        head(&run).starts_with(" dzc   ◞ waking · boot  "),
        "+210 ms: {}",
        head(&run)
    );
    run.send(Msg::Status(waking("agent"))).after(120);
    assert!(
        head(&run).starts_with(" dzc   ◟ waking · agent  "),
        "+330 ms: {}",
        head(&run)
    );
    run.send(Msg::Status(waking("mounts"))).after(100);
    assert!(
        head(&run).starts_with(" dzc   ◜ waking · mounts  "),
        "+430 ms: {}",
        head(&run)
    );
    assert_eq!(table(&run), still, "the table does not flash or reorder");
    assert!(
        run.asked.iter().all(|c| *c == Cmd::Status),
        "{:?}",
        run.asked
    );
}

/// Board tui-03, its last frame: awake. The wake is said as every surface says it, for five seconds, and with
/// nothing running the header counts down to sleep. The live view's own `w` is said as its (the engine names the
/// client that asked), never as the command line's `dzc wake`.
#[test]
fn board_03_awake_says_the_wake_then_counts_down() {
    let mut run = Run::opened(asleep(), vec![db(360 * MIN), tmp(540 * MIN)]);
    let still = table(&run);
    let waking = engine(json!({"vm": "waking", "running": 0, "step": "mounts"}));
    run.send(event(EventKind::Engine(waking)));
    run.now = NOW + 431;
    run.send(event(EventKind::Wake {
        cause: "control: engine.wake".into(),
        took_ms: 431,
        stages: Vec::new(),
        container: None,
        client: Some("top".into()),
    }));
    let up = json!({"since_ms": NOW + 431, "running": 0, "footprint_bytes": 196 << 20, "sleeps_at_ms": NOW + 431 + 30 * MIN});
    run.send(event(EventKind::Engine(engine(up))));
    assert_eq!(
        head(&run),
        format!(
            " dzc   ● awake 0s · VM 196 MB · woke in 431 ms for the live view{:>35}\n 0 awake · 1 asleep · 1 failed     sleeps in 30:00 unless something runs",
            "0.1.0"
        )
    );
    assert_eq!(table(&run), still);
    // Once it is awake nothing asks again, and the screen moves once a second, for the countdown.
    let asked = run.asked.len();
    assert_eq!(run.model.tick_after_ms(), 1000);
    run.after(1000).after(1000).after(1000).after(1000);
    assert!(
        head(&run).contains("● awake 4s · VM 196 MB · woke in 431 ms"),
        "{}",
        head(&run)
    );
    run.after(1000);
    assert!(
        head(&run).starts_with(" dzc   ● awake 5s · VM 196 MB  "),
        "{}",
        head(&run)
    );
    assert!(
        head(&run).ends_with("sleeps in 29:55 unless something runs"),
        "{}",
        head(&run)
    );
    assert_eq!(run.asked.len(), asked);
}

/// A container's wake said in the header: its parts when the window has room, and given up whole when it has not
/// (found on a real engine: `· engine 221 ms,` was cut there, and the version pushed off).
#[test]
fn a_wakes_parts_are_given_up_whole_in_a_narrow_header() {
    let mut run = Run::opened(asleep(), vec![db(360 * MIN)]);
    run.now = NOW + 702;
    run.send(event(EventKind::Wake {
        cause: "published port 5432".into(),
        took_ms: 702,
        stages: vec![("engine".into(), 431), ("container".into(), 271)],
        container: Some(id("shop-db-1")),
        client: None,
    }));
    let up = json!({"since_ms": NOW + 702, "running": 1, "footprint_bytes": 196 << 20});
    run.send(event(EventKind::Engine(engine(up))));
    let wide = run.text(140, 2);
    assert!(
        wide.lines()
            .next()
            .unwrap()
            .contains("woke in 702 ms for a connection to :5432 · engine 431 ms, shop-db-1 271 ms"),
        "{wide}"
    );
    let narrow = head(&run);
    let first = narrow.lines().next().unwrap();
    assert!(
        first.contains("woke in 702 ms for a connection to :5432")
            && !first.contains("engine 431")
            && first.ends_with("0.1.0"),
        "{narrow}"
    );
}

/// Board tui-03, when the engine tells each step itself: the stream wins and nothing is asked.
#[test]
fn board_03_steps_told_by_events_are_not_asked_for() {
    let mut run = Run::opened(asleep(), vec![db(360 * MIN)]);
    let waking = |step: &str| engine(json!({"vm": "waking", "running": 0, "step": step}));
    run.send(event(EventKind::Engine(waking("boot"))))
        .after(100);
    assert_eq!(run.asked, [Cmd::Status]);
    run.send(event(EventKind::Engine(waking("agent"))));
    // An answer that was on its way does not take the step back.
    run.send(Msg::Status(waking("boot")));
    assert!(head(&run).contains("waking · agent"), "{}", head(&run));
    run.after(100).after(100).after(100);
    assert_eq!(
        run.asked,
        [Cmd::Status],
        "no more asking once an event told a step"
    );
    // A wake that fails stops the asking too, and nothing tries again by itself.
    let failed = json!({"vm": "failed", "running": 0, "problem": {"code": "wake-failed", "message": "the VM did not start"}});
    run.send(event(EventKind::Engine(engine(failed))))
        .after(100)
        .after(5000);
    assert_eq!(run.asked, [Cmd::Status]);
    assert!(
        head(&run).contains("✗ failed · the VM did not start"),
        "{}",
        head(&run)
    );
    run.keys("r");
    assert_eq!(
        run.asked.last(),
        Some(&Cmd::WakeEngine),
        "r is a person choosing to try again"
    );
}

/// Board tui-04: the filter narrows by every word at once and says how much it leaves; number keys sort.
#[test]
fn board_04_filter_and_sort() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats())).keys("/asleep shop");
    run.assert_screen(
        100,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                0.1.0
 /asleep shop▏                                                                  1 of 5 · esc clears

     NAME           STATE       MEM       ADDRESS                       LAST WOKE BY
 shop · compose
   · shop-db-1      asleep      [64 MB]   db.shop.containers.doze:5432  a connection 702 ms

 ⏎ wake shop-db-1  l logs  s shell (wakes it)  d details  x stop  / filter  : go to  ? keys  q quit",
    );
    assert_eq!(
        run.model.selected,
        Some(id("shop-db-1")),
        "the selection follows what is shown"
    );
    // ⏎ keeps the filter and gives the keys back; q then leaves (while typing, q is a letter).
    run.send(Msg::Key(Key::Backspace)).keys("q");
    assert!(!run.model.quit && run.model.filter.text == "asleep shoq");
    run.keys("\n");
    assert!(
        run.text(100, 8).contains(" /asleep shoq   "),
        "no cursor once typed"
    );
    assert!(run.text(100, 8).contains("0 of 5 · esc clears"));
    run.keys("\x1b");
    assert!(run.model.filter.text.is_empty());

    // 3 sorts by CPU, largest first, inside each group; 3 again turns it round.
    let names = |run: &Run| -> Vec<String> {
        run.model
            .groups()
            .iter()
            .flat_map(|g| g.rows.iter().map(|r| r.row.name.clone()))
            .collect()
    };
    run.keys("3");
    assert_eq!(
        names(&run),
        [
            "shop-web-1",
            "shop-api-1",
            "shop-db-1",
            "happy_kare",
            "build-tmp"
        ]
    );
    run.keys("3");
    assert_eq!(names(&run)[..3], ["shop-db-1", "shop-api-1", "shop-web-1"]);
    run.keys("1q");
    assert!(run.model.quit);
}

/// The streams keep the view true: a container made, changed and removed; a refusal said for five seconds; the
/// engine gone, and coming back only when the person asks.
#[test]
fn the_view_follows_the_engines_events() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats()));
    let mut woken = db(0);
    woken.phase = doze_containers_client::control::ContainerPhase::Waking;
    run.send(event(EventKind::Container(Box::new(woken))));
    assert!(run.text(100, 13).contains("◌ shop-db-1      waking"));
    assert_eq!(run.model.tick_after_ms(), 100);
    run.send(event(EventKind::ContainerRemoved {
        id: id("shop-db-1"),
    }));
    assert!(!run.text(100, 13).contains("shop-db-1"));
    run.send(event(EventKind::Container(Box::new(tmp(0)))));
    assert_eq!(
        run.model.containers.len(),
        4,
        "an event for a known container replaces it"
    );

    run.send(Msg::Refused("the port 5432 is taken".into()));
    assert_eq!(head(&run).lines().nth(1), Some(" the port 5432 is taken"));
    run.after(5000);
    assert!(head(&run).contains("3 awake · 1 failed"), "{}", head(&run));

    run.send(Msg::Lost("the engine closed the stream".into()));
    assert_eq!(
        head(&run),
        format!(
            " dzc   ! not answering · the engine closed the stream{:>46}\n trying again by itself · r tries now · start it: dzc wake · check: dzc doctor",
            "0.1.0"
        )
    );
    assert!(
        run.text(100, 13)
            .ends_with(" r try again  L engine log  / filter  : go to  ? keys  q quit\n")
    );
    assert!(
        run.text(100, 13).contains("shop-web-1"),
        "what was last known stays on screen"
    );
    // It tries the connection again by itself (which wakes no VM: an open view holds the daemon anyway), one
    // second after the loss and then less and less often; nothing wakes by itself.
    run.after(999);
    assert_eq!(run.asked, []);
    run.after(1);
    assert_eq!(run.asked, [Cmd::Reconnect(Some(2))]);
    run.after(1999);
    assert_eq!(run.asked.len(), 1);
    run.after(60_000).keys("w\n");
    assert!(run.asked.iter().all(|c| !c.wakes()), "{:?}", run.asked);
    run.asked.clear();
    run.keys("r");
    assert_eq!(
        run.asked,
        [Cmd::Reconnect(Some(2))],
        "from the event after the last one folded"
    );
    run.send(Msg::Snapshot(Box::new(Snapshot {
        engine: asleep(),
        containers: vec![db(MIN)],
        images: Vec::new(),
        volumes: Vec::new(),
        disk: None,
        reclaimable: None,
    })));
    assert_eq!(run.model.link, Link::Up);
    assert!(head(&run).contains("· asleep"));
    run.send(Msg::Key(Key::Interrupt));
    assert!(run.model.quit);
}
