//! The home screen of a wide window: what sleeping gives back, the list of containers and the panel beside it.
#![allow(clippy::panic, reason = "a test says what it could not find")]
mod support;

use doze_containers_tui::Msg;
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
    // What the sleeper held, beside what the awake ones hold.
    let (_, saving) = row_of(&screen, "given back by 1 sleeping container");
    assert!(
        saving.contains("64 MB given") && saving.contains("awake"),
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
    assert!(!bottom.contains("shop · compose"), "{bottom}");
    assert!(
        !bottom.contains("more"),
        "no container is out of sight: {bottom}"
    );
}
