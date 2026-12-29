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

/// A command that is cut at the window's edge cannot be typed: it goes on under itself.
#[test]
fn the_engine_screen_says_what_needs_you_whole() {
    let needs = json!([{
        "code": "host", "kind": "other-machine", "since_ms": 1,
        "message": "The virtual machine is still that of 0.1.11, and the engine is 0.1.13: what 0.1.13 repairs in it \
                    holds once it has started anew",
    }]);
    let mut run = Run::opened(
        engine(json!({"vm": "awake", "needs_you": needs})),
        containers(),
    );
    run.keys(":engine\n");
    let text = run.text(80, 24);
    // The frame's own strokes are no words.
    let said: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || "│┃".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    let said = said.join(" ");
    assert!(
        said.contains("notice The virtual machine is still that of 0.1.11")
            && said.contains(
                "dzc start NAME for each container that ran, also one with --restart always"
            ),
        "{text}"
    );
}
