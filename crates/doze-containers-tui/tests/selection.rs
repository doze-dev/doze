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

/// The filter shows what is awake: one that falls asleep or gets another name by itself leaves the list, and a key
/// pressed at that moment does nothing to the row that takes its place.
#[test]
fn a_key_meant_for_one_that_the_filter_hides_does_nothing_to_its_neighbour() {
    let changed = |change: fn(&mut ContainerView)| {
        let mut run = Run::opened(awake(), world());
        run.keys("/shop-\n");
        run.keys("g");
        assert_eq!(run.model.selected, Some(id("shop-api-1")));
        let mut c = world()
            .into_iter()
            .find(|c| c.name == "shop-api-1")
            .unwrap();
        change(&mut c);
        run.send(event(EventKind::Container(Box::new(c))));
        assert_ne!(run.model.selected, Some(id("shop-api-1")));
        run.asked.clear();
        run
    };
    for key in ["x", "R", "z", "\n"] {
        let mut run = changed(|c| c.name = "blog-1".into());
        run.keys(key);
        assert!(run.asked.is_empty(), "{key:?}: {:?}", run.asked);
        assert!(run.model.stopping.is_empty() && run.model.ask.is_none());
        let text = run.text(120, 40);
        let said = "shop-api-1 no longer matches the filter, nothing was done: ";
        assert!(text.contains(said), "{text}");
        run.keys("x");
        assert_eq!(run.asked.len(), 1, "{key:?}");
    }
    // It is shown again: it was the one chosen.
    let mut run = changed(|c| c.name = "blog-1".into());
    let c = world()
        .into_iter()
        .find(|c| c.name == "shop-api-1")
        .unwrap();
    run.send(event(EventKind::Container(Box::new(c))));
    assert_eq!(run.model.selected, Some(id("shop-api-1")));
}

/// One who types a filter that hides the selected row sees what is left, and means that.
#[test]
fn a_filter_typed_by_hand_moves_the_selection_with_it() {
    let mut run = Run::opened(awake(), world());
    run.keys("g");
    let first = run.model.selected.clone();
    run.keys("/web");
    run.keys("\n");
    assert_ne!(run.model.selected, first);
    run.asked.clear();
    run.keys("x");
    assert_eq!(run.asked.len(), 1);
}
