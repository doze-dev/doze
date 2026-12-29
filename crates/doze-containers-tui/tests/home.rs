//! The home screen of a wide window: what sleeping gives back, the list of containers and the panel beside it.
#![allow(clippy::panic, reason = "a test says what it could not find")]
mod support;

use doze_containers_client::control::EventKind;
use doze_containers_tui::{Ask, Cmd, Key, Msg};
use ratatui_core::style::Color;
use support::*;

/// The number of the first row of `screen` that holds `words`, and the row.
fn row_of<'a>(screen: &'a str, words: &str) -> (usize, &'a str) {
    screen
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(words))
        .unwrap_or_else(|| panic!("no {words:?} in\n{screen}"))
}

#[test]
fn a_wide_window_shows_the_saving_the_list_and_the_selected_one() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats())).keys("j");
    let screen = run.text(130, 34);
    // What the sleeper held, beside what is still held.
    let (_, saving) = row_of(&screen, "given back by 1 sleeping container");
    assert!(
        saving.contains("64 MB given") && saving.contains("held"),
        "{saving}"
    );
    // Two lines a container: its state and memory, then its image, address and age.
    let (at, first) = row_of(&screen, "· shop-db-1");
    assert!(
        first.contains("asleep") && first.contains("[64 MB]"),
        "{first}"
    );
    let second = screen.lines().nth(at + 1).unwrap();
    assert!(second.contains("db.shop.containers.doze:5432"), "{screen}");
    // The panel beside says of it what its details screen says.
    assert!(screen.contains("╭─ Containers"), "{screen}");
    assert!(screen.contains("╭─ shop-db-1"), "{screen}");
    assert!(screen.contains("last woken by"), "{screen}");
    assert!(screen.lines().last().unwrap().contains("q quit"));
    // Looking asked the engine for nothing.
    assert_eq!(run.asked, []);
    run.model.color = true;
    let drawn = run.terminal(130, 34);
    let column = first.chars().position(|c| c == '·').unwrap();
    let (x, y) = (u16::try_from(column).unwrap(), u16::try_from(at).unwrap());
    let cell = &drawn.backend().buffer()[(x, y)];
    assert_eq!(cell.fg, Color::Indexed(69), "a sleeper has its own colour");
    assert_eq!(
        cell.bg,
        Color::Indexed(237),
        "and the selected one a ground"
    );
}

#[test]
fn a_narrower_or_shorter_window_keeps_the_table() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats()));
    for (width, height) in [(109, 34), (130, 17)] {
        let screen = run.text(width, height);
        assert!(
            screen.contains("NAME") && screen.contains("STATE"),
            "{screen}"
        );
        assert!(!screen.contains('╭'), "{screen}");
    }
}

#[test]
fn a_short_list_keeps_the_selected_one_in_sight_and_counts_the_rest() {
    let mut run = Run::opened(awake(), containers());
    let top = run.text(130, 18);
    assert!(
        top.contains("↓ 1 more") && !top.contains("● happy_kare"),
        "{top}"
    );
    run.keys("jjjjjjjj");
    let bottom = run.text(130, 18);
    assert!(bottom.contains("● happy_kare"), "{bottom}");
    // The rows scrolled past keep their heading over what is left of them.
    let (heading, _) = row_of(&bottom, "shop · compose");
    let (first, _) = row_of(&bottom, "shop-db-1");
    assert!(heading < first && bottom.contains("↑ 1 more"), "{bottom}");
}

#[test]
fn the_search_box_finds_an_action_and_runs_it_as_its_key_would() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Key(Key::Jump));
    let unsaid = run.text(130, 34);
    assert!(unsaid.contains("Logs of shop-api-1"), "{unsaid}");
    assert!(!unsaid.contains("Logs of shop-db-1"), "{unsaid}");
    run.keys("sleep web");
    let screen = run.text(130, 34);
    assert!(
        screen.contains("Find anything") && screen.contains("Sleep shop-web-1"),
        "{screen}"
    );
    run.keys("\n");
    assert_eq!(run.asked, [Cmd::Sleep(id("shop-web-1"))]);
    assert_eq!(run.model.palette, None, "it closes on what it did");
    // A removal is still asked about, and typing j, k and q only types.
    run.asked.clear();
    run.send(Msg::Key(Key::Jump)).keys("remove build\n");
    assert_eq!(
        run.model.ask,
        Some(Ask::Container {
            id: id("build-tmp")
        })
    );
    assert_eq!(run.asked, []);
    run.keys("n");
    run.send(Msg::Key(Key::Jump)).keys("jkq");
    assert!(run.text(80, 20).contains("nothing is called that"));
    assert!(!run.model.quit);
    run.keys("\x1b");
    assert_eq!(run.model.palette, None);
}

#[test]
fn a_wake_is_told_in_the_panel_and_remembered_in_its_bar() {
    let mut run = Run::opened(awake(), containers());
    run.keys("j");
    run.after(10 * MIN);
    run.send(event(EventKind::Wake {
        cause: "published port 5432".into(),
        took_ms: 702,
        stages: Vec::new(),
        container: Some(id("shop-db-1")),
        client: None,
    }));
    let mut db = containers();
    let db = db.remove(1);
    run.send(event(EventKind::Container(Box::new(container(
        "shop-db-1",
        "running",
        &[(5432, 5432)],
        serde_json::json!({"project": "shop", "image": db.image}),
    )))));
    run.after(1_000);
    let screen = run.text(130, 34);
    assert!(screen.contains("✓ shop-db-1 woke in 702 ms"), "{screen}");
    assert!(screen.contains("Since you opened this"), "{screen}");
    let (_, said) = row_of(&screen, "asleep 10m");
    assert!(said.contains("awake"), "{said}");
}

#[test]
fn memory_is_drawn_from_the_samples_seen_since_it_opened() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats()));
    let first = run.text(130, 34);
    assert!(first.contains("Memory  60 MB, at most 60 MB"), "{first}");
    assert!(!first.contains("██"), "one sample is one bar: {first}");
    run.send(Msg::Stats(stats()));
    let screen = run.text(130, 34);
    assert!(screen.contains("Memory  60 MB, at most 60 MB"), "{screen}");
    assert!(screen.contains("██"), "{screen}");
}

#[test]
fn the_panel_ends_with_the_selected_ones_last_lines_read_without_a_wake() {
    let mut run = Run::opened(awake(), containers());
    run.model.size = Some((130, 44));
    run.asked.clear();
    run.send(Msg::Tick);
    let [Cmd::Why { id, .. }] = run.asked.as_slice() else {
        panic!("one read of the log: {:?}", run.asked);
    };
    let id = id.clone();
    // Nothing has changed, so nothing is read again.
    run.send(Msg::Tick);
    assert_eq!(run.asked.len(), 1, "{:?}", run.asked);
    let lines = ["one", "two", "three", "four", "listening on 80"];
    run.send(Msg::WhyLines {
        id,
        lines: Ok(lines.iter().map(|l| (*l).to_owned()).collect()),
    });
    let screen = run.text(130, 44);
    assert!(
        screen.contains("Last lines  reading wakes nothing"),
        "{screen}"
    );
    assert!(screen.contains("listening on 80"), "{screen}");
    assert!(!screen.contains("│ one "), "only the last four: {screen}");
    // A read that failed says so where the lines were.
    let id = run.model.selected.clone().unwrap();
    run.send(Msg::WhyLines {
        id,
        lines: Err("connection reset".into()),
    });
    let screen = run.text(130, 44);
    assert!(screen.contains("its log could not be read"), "{screen}");
}
