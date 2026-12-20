//! The worst a window is given: long names, many ports, a pane longer than the window, a long refusal.
mod support;

use doze_containers_tui::{Key, Msg};
use support::*;

/// A container publishing twelve ports.
fn many_ports() -> Run {
    let ports: Vec<(u16, u16)> = (0..12).map(|n| (40000 + n, 8000 + n)).collect();
    let mut c = containers();
    c.push(container(
        "zz-payments-reconciliation-nightly-settlement-service-replica-02",
        "running",
        &ports,
        serde_json::json!({}),
    ));
    Run::opened(awake(), c)
}

#[test]
fn many_ports_fold_into_a_count_beside_the_list() {
    let mut run = many_ports();
    run.keys("G");
    let screen = run.text(130, 44);
    assert!(screen.contains("and 10 more"), "{screen}");
    assert!(!screen.contains("40005"), "{screen}");
}

#[test]
fn a_panel_too_short_says_where_the_rest_is() {
    let mut run = many_ports();
    run.keys("G");
    let screen = run.text(110, 18);
    assert!(screen.contains("d shows the rest"), "{screen}");
}

#[test]
fn a_long_pane_counts_what_is_below_and_stops_at_its_end() {
    let mut run = many_ports();
    run.model.size = Some((80, 16));
    run.keys("Gd");
    let top = run.text(80, 16);
    assert!(top.contains(" below · j k scroll"), "{top}");
    run.keys("G");
    let end = run.text(80, 16);
    assert!(
        end.contains(" above · j k scroll") && !end.contains(" below"),
        "{end}"
    );
    // Past the end is the end: one step up moves at once.
    run.keys("jjjjjjjjk");
    assert!(run.text(80, 16).contains("1 below"), "{}", run.text(80, 16));
}

#[test]
fn a_long_refusal_is_said_whole() {
    let mut run = Run::opened(awake(), containers());
    let why = format!(
        "container web could not be started: {}the end of it",
        "driver failed ".repeat(9)
    );
    run.send(Msg::Refused(why));
    for (w, h) in [(80, 24), (130, 34)] {
        let screen = run.text(w, h);
        assert!(
            screen.contains("In full") && screen.contains("the end of it"),
            "{screen}"
        );
    }
}

#[test]
fn a_name_in_the_search_box_is_cut_only_after_its_hint_is_gone() {
    let mut run = many_ports();
    run.keys("G");
    run.send(Msg::Key(Key::Jump));
    let screen = run.text(60, 15);
    assert!(
        screen.contains("↓ ") && screen.contains(" more"),
        "{screen}"
    );
    assert!(screen.contains("Connect to zz-payments"), "{screen}");
}

#[test]
fn a_refusal_that_fits_its_row_is_not_said_twice() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Refused("shop-db-1 is in use: stop it first".into()));
    let screen = run.text(80, 24);
    assert!(!screen.contains("In full"), "{screen}");
}
