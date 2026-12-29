//! What is selected stays what it is while containers go, come and are made anew.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::{ContainerPhase, ContainerView, EventKind};
use doze_containers_tui::{Cmd, Screen};
use support::*;

fn removed(run: &mut Run, name: &str) {
    run.send(event(EventKind::ContainerRemoved { id: id(name) }));
}

fn anew(run: &mut Run, name: &str) -> String {
    let mut c: ContainerView = world().into_iter().find(|c| c.name == name).unwrap();
    c.id = format!("{:0>64}", "beef");
    let new = c.id.clone();
    run.send(event(EventKind::Container(Box::new(c))));
    new
}

/// Compose makes a service anew: it is removed, and one of the same name comes. The selection waited for it, and a key
/// pressed in between does nothing to the neighbour.
#[test]
fn the_selection_follows_a_container_that_is_made_anew() {
    let mut run = Run::opened(awake(), world());
    run.keys("g");
    assert_eq!(run.model.selected, Some(id("shop-api-1")));
    removed(&mut run, "shop-api-1");
    let new = anew(&mut run, "shop-api-1");
    assert_eq!(run.model.selected, Some(new.clone()));
    run.asked.clear();
    run.keys("x");
    assert_eq!(run.asked, [Cmd::Stop(new)]);
}

#[test]
fn a_key_meant_for_one_that_has_gone_does_nothing_to_its_neighbour() {
    for key in ["x", "R", "z", "s", "\n", "\x7f"] {
        let mut run = Run::opened(awake(), world());
        run.keys("g");
        removed(&mut run, "shop-api-1");
        run.asked.clear();
        run.keys(key);
        assert!(
            run.asked.is_empty() && run.model.ask.is_none(),
            "{key:?}: {:?}",
            run.asked
        );
        assert!(run.model.stopping.is_empty());
        for (width, height) in [(60, 20), (80, 24), (120, 40)] {
            let text = run.text(width, height);
            assert!(
                text.contains("shop-api-1 is gone, nothing was done: "),
                "{text}"
            );
        }
        // Told so, the next key is for the one there now.
        run.keys("x");
        assert_eq!(run.asked.len(), 1, "{key:?}");
    }
    // One who moves has seen what is there.
    let mut run = Run::opened(awake(), world());
    run.keys("g");
    removed(&mut run, "shop-api-1");
    run.asked.clear();
    run.keys("jx");
    assert_eq!(run.asked.len(), 1);
}

/// Its own screen goes with it too, and a question about one that has gone does not stand.
#[test]
fn a_containers_screen_follows_it_and_a_question_goes_with_it() {
    let mut run = Run::opened(awake(), world());
    run.keys("gd");
    removed(&mut run, "shop-api-1");
    let new = anew(&mut run, "shop-api-1");
    assert!(matches!(&run.model.screen, Screen::Details { id, .. } if *id == new));
    let mut run = Run::opened(awake(), world());
    let mut gone = world()[3].clone();
    gone.phase = ContainerPhase::Exited;
    gone.exit_code = Some(0);
    run.send(event(EventKind::Container(Box::new(gone))));
    run.keys("G\x7f");
    assert!(run.model.ask.is_some());
    removed(&mut run, "happy_kare");
    assert!(run.model.ask.is_none());
}
