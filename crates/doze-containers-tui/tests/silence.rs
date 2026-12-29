//! An engine that takes what it is asked and does not answer.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_tui::{Cmd, Msg};
use support::*;

const SIZES: [(u16, u16); 3] = [(60, 20), (80, 24), (120, 40)];

/// Before the engine has said anything nothing is counted: not `0 awake`, and not that there are no containers.
#[test]
fn nothing_is_counted_before_the_engine_has_said_anything() {
    let mut run = Run::new();
    for (width, height) in SIZES {
        let text = run.text(width, height);
        assert!(text.starts_with(" dzc   reading the engine…"), "{text}");
        assert!(
            !text.contains(" awake") && !text.contains("No containers"),
            "{text}"
        );
    }
    assert!(run.model.tick_after_ms() <= 1000);
    run.after(7000);
    let text = run.text(80, 24);
    assert!(
        text.contains(" ! the engine has not answered for 7s\n"),
        "{text}"
    );
    assert_eq!(run.looked, [Cmd::Knock]);
    run.send(Msg::Lost("no engine".into()));
    assert!(run.text(80, 24).contains("not answering"));
}

/// One that says hello and answers a knock, and never the first reading: that nothing comes is said all the same.
#[test]
fn a_first_reading_that_never_comes_is_said() {
    let mut run = Run::new();
    for _ in 0..4 {
        run.after(3000);
        run.send(Msg::Answered);
        run.send(Msg::Stats(stats()));
    }
    for (width, height) in SIZES {
        let text = run.text(width, height);
        assert!(
            text.contains(" ! the engine has not answered for 12s"),
            "{text}"
        );
    }
    run.send(Run::snapshot(awake(), containers()));
    let text = run.text(80, 24);
    assert!(
        !text.contains("not answered") && text.contains("shop-api-1"),
        "{text}"
    );
}

/// While containers run the engine says every other second what they use. When that stops it is asked whether it is
/// there; until it answers, what is on screen is what it last said, and so it is called.
#[test]
fn an_engine_that_falls_silent_is_said_to_and_the_rows_stay() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Stats(stats()));
    run.looked.clear();
    assert!(run.model.tick_after_ms() <= 5000);
    run.after(4000);
    assert!(run.looked.is_empty());
    run.after(1000);
    assert_eq!(run.looked, [Cmd::Knock]);
    run.after(2000);
    assert!(
        !run.text(120, 40).contains("not answered"),
        "it may be busy"
    );
    run.after(10_000);
    for (width, height) in SIZES {
        let text = run.text(width, height);
        assert!(
            text.contains(" ! the engine has not answered for 12s"),
            "{text}"
        );
        assert!(text.contains("shop-api-1"), "{text}");
    }
    assert!(run.text(80, 24).contains(": this is what it last said"));
    // On every screen, a log too.
    for keys in ["l", "\x1b:vol\n"] {
        run.keys(keys);
        assert!(
            run.text(80, 24).contains("has not answered for"),
            "{keys:?}"
        );
    }
    run.send(Msg::Answered);
    assert!(!run.text(80, 24).contains("not answered"));
}

/// What a key asks for is waited for in the same way, also of an engine that has nothing to say by itself.
#[test]
fn a_key_that_gets_no_answer_says_so() {
    let mut run = Run::opened(asleep(), containers());
    run.send(Msg::Asked).after(1000);
    run.send(Msg::Asked).after(2500);
    assert!(run.text(80, 24).contains("has not answered for 3s"));
    run.send(Msg::Answered);
    assert!(
        run.model.tick_after_ms() > 1000,
        "and nothing ticks after it"
    );
}
