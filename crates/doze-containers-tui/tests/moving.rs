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
    assert!(run.text(100, 20).contains("Find anything"));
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

#[test]
fn a_capital_r_restarts_a_running_container_once() {
    let mut run = Run::opened(awake(), containers());
    run.keys("RR");
    assert!(
        matches!(&run.asked[..], [Cmd::Restart { id: of, .. }] if *of == id("shop-api-1")),
        "{:?}",
        run.asked
    );
    assert!(run.asked[0].wakes());
    // A stopped one is started with ⏎ instead.
    run.asked.clear();
    run.keys("jjjR");
    assert_eq!(run.model.selected, Some(id("build-tmp")));
    assert_eq!(run.asked, []);
}

#[test]
fn q_goes_back_a_level_and_quits_only_from_the_list() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l");
    assert!(run.model.logs.is_some());
    run.keys("q");
    assert!(run.model.logs.is_none() && !run.model.quit);
    run.keys("de");
    run.keys("q");
    assert!(
        run.text(100, 20).contains("› shop-api-1"),
        "still on its details"
    );
    run.keys("q");
    assert_eq!(run.model.screen, Screen::Containers);
    // From an image to its container, and back to the images.
    run.keys(":images\n").stock(shelf());
    let images = run.model.screen.clone();
    run.keys("\n");
    run.keys("q");
    assert_eq!(run.model.screen, images);
    run.keys("q");
    assert_eq!(run.model.screen, Screen::Containers);
    assert!(!run.model.quit);
    run.keys("q");
    assert!(run.model.quit);
}

#[test]
fn quit_in_the_search_box_quits_from_anywhere() {
    let mut run = Run::opened(awake(), containers());
    run.keys("l");
    run.send(Msg::Key(Key::Jump));
    for c in "quit".chars() {
        run.send(Msg::Key(Key::Char(c)));
    }
    run.keys("\n");
    assert!(run.model.quit);
}

#[test]
fn a_long_image_list_says_what_is_out_of_sight() {
    let mut run = Run::opened(awake(), containers());
    let mut many = shelf();
    let one = many.images[0].clone();
    many.images = (0..30)
        .map(|n| {
            let mut image = one.clone();
            image.digest = format!("sha256:{n:064}").parse().unwrap();
            image.references = vec![format!("registry.example.com/team/service-{n:02}:latest")];
            image
        })
        .collect();
    run.keys(":images\n").stock(many);
    let top = run.text(100, 14);
    assert!(top.contains("↓ 22 more") && !top.contains('↑'), "{top}");
    run.keys(&"j".repeat(29));
    let end = run.text(100, 14);
    assert!(end.contains("↑ 22 more") && !end.contains('↓'), "{end}");
}

#[test]
fn a_filter_does_not_hide_what_a_key_did_or_what_was_refused() {
    let mut run = Run::opened(awake(), containers());
    run.keys("/shop\n");
    run.send(Msg::Said("copied web.shop.containers.doze".into()));
    let text = run.text(100, 14);
    assert!(
        text.contains("/shop   copied web.shop.containers.doze") && text.contains(" of 5"),
        "{text}"
    );
    run.send(Msg::Refused("the engine would not start it".into()));
    assert!(
        run.text(100, 14)
            .contains("/shop   the engine would not start it")
    );
}
