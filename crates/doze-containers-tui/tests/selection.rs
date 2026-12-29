//! What is selected stays what it is while containers go, come and are made anew.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::{ContainerPhase, ContainerView, EventKind};
use doze_containers_tui::{Cmd, Msg, Screen};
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

/// Compose makes a service anew: it is removed, and one of the same name comes. The selection stays on the row where the
/// person sees it, and a key that may have been meant for the one that went does nothing, and says why.
#[test]
fn the_selection_does_not_jump_to_a_container_that_is_made_anew() {
    let mut run = Run::opened(awake(), world());
    run.keys("g");
    assert_eq!(run.model.selected, Some(id("shop-api-1")));
    removed(&mut run, "shop-api-1");
    let seen = run.model.selected.clone().unwrap();
    anew(&mut run, "shop-api-1");
    assert_eq!(run.model.selected, Some(seen.clone()));
    run.asked.clear();
    run.keys("x");
    assert!(run.asked.is_empty(), "{:?}", run.asked);
    let text = run.text(120, 40);
    let said = "shop-api-1 went and came back, nothing was done: ";
    assert!(text.contains(said), "{text}");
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
    // It is shown again, and the person looks at the other one by now: no key reaches the one they do not see selected.
    for (first, stops) in [("", 0), ("l\x1b", 1)] {
        let mut run = changed(|c| c.name = "blog-1".into());
        let seen = run.model.selected.clone();
        run.keys(first);
        let c = world()
            .into_iter()
            .find(|c| c.name == "shop-api-1")
            .unwrap();
        run.send(event(EventKind::Container(Box::new(c))));
        assert_eq!(run.model.selected, seen);
        run.asked.clear();
        run.keys("x");
        assert_eq!(run.asked.len(), stops, "{first:?}: {:?}", run.asked);
    }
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

/// On a group's screen the service that was picked is picked again when Compose has made it anew, and Enter in between
/// opens nobody else's details.
#[test]
fn a_groups_screen_follows_the_service_that_was_picked() {
    let opened = |run: &mut Run| {
        run.keys("\n");
        match &run.model.screen {
            Screen::Details { id, .. } => Some(id.clone()),
            _ => None,
        }
    };
    let open = || {
        let mut run = Run::opened(awake(), world());
        run.keys("gk\n");
        assert!(matches!(run.model.screen, Screen::Stack(_)));
        run.keys("g");
        // As the person sees it, and picks it.
        assert_eq!(run.model.stack.as_ref().unwrap().row, 0);
        removed(&mut run, "shop-api-1");
        run
    };
    let mut run = open();
    assert_eq!(opened(&mut run), None);
    let text = run.text(120, 40);
    assert!(
        text.contains("shop-api-1 is gone, nothing was done: "),
        "{text}"
    );
    assert!(opened(&mut run).is_some_and(|of| of != id("shop-api-1")));
    let mut run = open();
    let new = anew(&mut run, "shop-api-1");
    assert_eq!(opened(&mut run), Some(new));
    // One who has moved since has picked another.
    let mut run = open();
    run.keys("G");
    let new = anew(&mut run, "shop-api-1");
    assert!(opened(&mut run).is_some_and(|of| of != new));
}

/// The log of one that is removed says so, and is the new one's as soon as there is one of its name; what a person
/// reads further up stays until they follow again.
#[test]
fn an_open_log_says_what_became_of_its_container_and_goes_on_with_the_new_one() {
    let open = || {
        let mut run = Run::opened(awake(), world());
        run.keys("gl");
        let lines = (0..100).map(|n| format!("old {n}")).collect();
        run.send(Msg::LogLines {
            id: id("shop-api-1"),
            lines,
            skipped: 0,
        });
        run
    };
    let mut run = open();
    removed(&mut run, "shop-api-1");
    let text = run.text(120, 20);
    let head = text.lines().next().unwrap();
    assert!(head.contains("shop-api-1"), "{head}");
    assert!(
        head.contains("removed · its log ends here · 100 lines kept"),
        "{head}"
    );
    run.asked.clear();
    let new = anew(&mut run, "shop-api-1");
    let reads = |run: &Run| {
        let of = |c: &Cmd| matches!(c, Cmd::Logs { id, .. } if *id == new);
        run.asked.iter().filter(|c| of(c)).count()
    };
    assert_eq!(reads(&run), 1, "{:?}", run.asked);
    assert!(run.text(120, 20).contains("it was made anew: "));
    let mut run = open();
    run.keys("kk");
    removed(&mut run, "shop-api-1");
    run.asked.clear();
    anew(&mut run, "shop-api-1");
    assert_eq!(reads(&run), 0, "{:?}", run.asked);
    assert!(run.text(120, 20).contains("old 90"));
    run.keys("f");
    assert_eq!(reads(&run), 1, "{:?}", run.asked);
}
