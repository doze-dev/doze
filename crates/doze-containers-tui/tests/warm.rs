//! How long the VM stays up, on the engine screen and in the search box. Asking never wakes anything.
mod support;

use doze_containers_tui::{Cmd, Key, Msg};
use serde_json::json;
use support::*;

fn kept(secs: u64) -> Run {
    Run::opened(
        engine(json!({"vm": "awake", "warm_secs": secs})),
        containers(),
    )
}

#[test]
fn the_engine_screen_shows_the_choice_and_steps_it() {
    let mut run = kept(1800);
    run.keys(":engine\n");
    let text = run.text(100, 24);
    assert!(
        text.contains("[30 min]") && text.contains("[ ] warm time"),
        "{text}"
    );
    run.keys("]");
    run.keys("[");
    assert_eq!(
        run.asked,
        [Cmd::KeepWarm(Some(3600)), Cmd::KeepWarm(Some(300))]
    );
    assert!(run.asked.iter().all(|c| !c.wakes()));
}

#[test]
fn the_search_box_sets_it_from_any_view() {
    let mut run = kept(1800);
    run.send(Msg::Key(Key::Jump));
    for c in "warm: always".chars() {
        run.send(Msg::Key(Key::Char(c)));
    }
    run.keys("\n");
    assert_eq!(run.asked, [Cmd::KeepWarm(None)]);
}
