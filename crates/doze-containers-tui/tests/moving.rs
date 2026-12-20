//! Getting from one place to another, and keys that must not act on what was not meant.
mod support;

use doze_containers_client::control::EventKind;
use doze_containers_tui::{Cmd, Key, Msg, Screen};
use support::*;

#[test]
fn pasted_text_is_typed_and_never_run_as_keys() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Pasted("proxy x".into()));
    assert_eq!((run.asked.len(), run.model.ask.clone()), (0, None));
    run.keys("/");
    run.send(Msg::Pasted("shop-\ndb".into()));
    assert_eq!(run.model.filter.text, "shop-db");
}

#[test]
fn a_removed_containers_place_is_taken_by_its_neighbour() {
    let mut run = Run::opened(awake(), containers());
    run.keys("jj");
    let shown: Vec<_> = run.model.selected.clone().into_iter().collect();
    run.send(event(EventKind::ContainerRemoved {
        id: shown[0].clone(),
    }));
    let now = run.model.selected.clone();
    assert_ne!(now, Some(id("shop-api-1")), "not back to the top");
    assert!(now.is_some() && now != Some(shown[0].clone()));
}

#[test]
fn the_search_box_opens_over_every_view() {
    let mut run = Run::opened(awake(), containers());
    run.keys(":images\n").stock(shelf());
    run.send(Msg::Key(Key::Jump));
    assert!(run.text(100, 20).contains("Do anything"));
    for c in "disk".chars() {
        run.send(Msg::Key(Key::Char(c)));
    }
    run.keys("\n");
    assert_eq!(run.model.screen, Screen::Disk);
}

#[test]
fn an_image_leads_to_a_container_that_uses_it_and_brackets_to_the_next() {
    let mut run = Run::opened(awake(), containers());
    run.keys(":images\n").stock(shelf());
    run.keys("\n");
    let Screen::Details { id: first, .. } = run.model.screen.clone() else {
        panic!("not on a container: {:?}", run.model.screen);
    };
    run.keys("]");
    let Screen::Details { id: next, .. } = run.model.screen.clone() else {
        panic!("left the details");
    };
    assert_ne!(first, next);
    run.keys("[");
    assert!(matches!(&run.model.screen, Screen::Details { id, .. } if *id == first));
}

#[test]
fn brackets_move_the_log_to_the_next_container() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l]");
    assert_eq!(
        run.model.logs.as_ref().map(|l| l.id.clone()),
        Some(id("shop-db-1"))
    );
    assert!(run.asked.contains(&Cmd::LogsStop));
}

#[test]
fn how_to_connect_is_copied_whole() {
    let mut run = Run::opened(awake(), containers());
    run.keys("jC");
    let copied = run.asked.iter().find_map(|c| match c {
        Cmd::Copy(a) => Some(a.at.copy.clone()),
        _ => None,
    });
    assert!(
        copied.is_some_and(|c| c.starts_with("psql ")),
        "{:?}",
        run.asked
    );
}
