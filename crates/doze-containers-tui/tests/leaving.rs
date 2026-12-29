//! Leaving while something a key asked for is half done.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_tui::{Cmd, Key, Msg};
use support::group::*;
use support::*;

/// A restart is a stop and a start: `q` between them says so, stays for any other key, and leaves by itself once the
/// container runs again, or at once with a second `q`.
#[test]
fn q_in_the_middle_of_a_restart_says_what_would_stay_stopped() {
    let mut run = Run::opened(awake(), containers());
    run.keys("GR");
    let restart = run.asked.last().unwrap().clone();
    assert!(matches!(restart, Cmd::Restart { .. }), "{restart:?}");
    for (width, height) in [(60, 20), (80, 24), (120, 40)] {
        run.model.leaving = false;
        run.keys("q");
        assert!(!run.model.quit);
        let text = run.text(width, height);
        assert!(
            text.contains(" happy_kare is being restarted, and would stay stopped.\n"),
            "{text}"
        );
        assert!(text.contains("q leave now    esc stay"), "{text}");
    }
    run.keys("\x1b");
    assert!(!run.model.leaving && !run.model.quit);
    // Ctrl-C too, on any screen, and a second one leaves.
    run.keys("?");
    run.send(Msg::Key(Key::Interrupt));
    assert!(run.text(80, 24).contains("being restarted"));
    let mut second = Run::new();
    second.model = run.model.clone();
    second.send(Msg::Key(Key::Interrupt));
    assert!(second.model.quit);
    run.send(Msg::Done(Box::new(restart)));
    assert!(run.model.quit, "it waited for the restart to be over");
}

/// Once it is over, or when it was one request, `q` leaves at once.
#[test]
fn q_leaves_at_once_when_nothing_is_cut_off() {
    let mut run = Run::opened(awake(), containers());
    run.keys("GR");
    let restart = run.asked.last().unwrap().clone();
    run.send(Msg::Done(Box::new(restart)));
    assert!(!run.model.quit);
    run.keys("xq");
    assert!(run.model.quit);
}

/// A group's members are all asked to stop at once: none is lost when the person leaves behind the key.
#[test]
fn a_groups_stops_go_out_together() {
    let mut run = shop_opened();
    run.keys("xy");
    let together = matches!(run.asked.last(), Some(Cmd::Together(all)) if all.len() > 1);
    assert!(together, "{:?}", run.asked);
}
