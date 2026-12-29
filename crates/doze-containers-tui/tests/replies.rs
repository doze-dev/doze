//! No key is met with silence, and what was said about one screen does not follow the person to another.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::EventKind;
use doze_containers_tui::{Cmd, Msg};
use support::*;

const SIZES: [(u16, u16); 3] = [(60, 20), (80, 24), (120, 40)];

#[test]
fn enter_on_a_container_nothing_reaches_says_so() {
    let mut run = Run::opened(
        awake(),
        vec![container("worker", "running", &[], serde_json::json!({}))],
    );
    let asked = run.asked.len();
    run.keys("\n");
    assert_eq!(run.asked.len(), asked);
    for (w, h) in SIZES {
        let screen = run.text(w, h);
        assert!(screen.contains("publishes no port"), "{screen}");
    }
}

#[test]
fn an_order_by_a_column_that_is_not_there_is_said() {
    let mut run = Run::opened(awake(), containers());
    run.model.size = Some((80, 24));
    run.keys("6");
    assert!(run.text(80, 24).contains("sorted by how often each woke"));
    run.keys("6");
    assert!(run.text(80, 24).contains("woke, the other way round"));
    run.after(60_000);
    run.keys("2");
    let screen = run.text(80, 24);
    assert!(
        !screen.contains("sorted by") && screen.contains("STATE▾"),
        "{screen}"
    );
    // The wide window lists containers without columns: every order is said there.
    run.model.size = Some((120, 40));
    run.keys("4");
    assert!(run.text(120, 40).contains("sorted by memory"));
}

#[test]
fn names_with_numbers_are_in_the_order_people_count_in() {
    let named = |n: &str| container(n, "running", &[], serde_json::json!({}));
    let run = Run::opened(
        awake(),
        ["c10", "c2", "c1", "c11"]
            .iter()
            .map(|n| named(n))
            .collect(),
    );
    for (w, h) in SIZES {
        let screen = run.text(w, h);
        let at = |n: &str| screen.find(&format!("● {n} ")).unwrap();
        let order = [at("c1"), at("c2"), at("c10"), at("c11")];
        assert!(order.is_sorted(), "{screen}");
    }
}

#[test]
fn a_refusal_stays_on_the_screen_it_was_about() {
    let mut run = Run::opened(awake(), containers());
    run.send(Msg::Refused(
        "shop-web-1 is awake: stop it first (x)".into(),
    ));
    run.keys("j");
    assert!(
        run.text(80, 24).contains("stop it first"),
        "still this screen"
    );
    run.keys("d");
    assert!(!run.text(80, 24).contains("stop it first"));
}

#[test]
fn a_wrong_word_is_answered() {
    let mut run = Run::opened(awake(), containers());
    run.model.ask = Some(doze_containers_tui::Ask::CleanVolumes {
        typed: String::new(),
    });
    run.keys("volume\n");
    assert!(!run.asked.iter().any(|c| matches!(c, Cmd::Clean { .. })));
    for (w, h) in SIZES {
        let screen = run.text(w, h);
        assert!(screen.contains("nothing removed"), "{screen}");
    }
}

#[test]
fn a_shell_in_a_stopped_container_is_refused_with_why() {
    let mut run = Run::opened(
        awake(),
        vec![container(
            "job",
            "exited",
            &[],
            serde_json::json!({"exit_code": 0}),
        )],
    );
    run.keys("s");
    assert!(!run.asked.iter().any(|c| matches!(c, Cmd::Shell(_))));
    assert!(
        run.text(80, 24)
            .contains("job is stopped, so nothing runs in it")
    );
}

/// Between two tries `x` ends the loop. An engine that found nothing to stop starts it again: that is said, not that
/// it stopped.
#[test]
fn a_container_between_two_tries_can_be_stopped() {
    let mut api = container("api", "exited", &[], serde_json::json!({"exit_code": 1}));
    api.request.restart = serde_json::from_value(serde_json::json!("Always")).unwrap();
    let mut run = Run::opened(awake(), vec![api]);
    // It is not one of the stopped ones that are cleared away.
    run.keys("X");
    assert_eq!(run.model.ask, None);
    let legend = run.text(80, 24);
    assert!(!run.text(120, 40).contains("X clear"));
    assert!(
        legend.contains("x stop") && legend.contains("⌫ remove"),
        "{legend}"
    );
    run.keys("x");
    assert_eq!(run.asked.last(), Some(&Cmd::Stop(id("api"))));
    assert!(run.text(80, 24).contains("stopping…"));
    run.send(Msg::StopAnswered { id: id("api") });
    run.send(Msg::NothingToStop { id: id("api") });
    let screen = run.text(120, 40);
    assert!(screen.contains("restarting (1)"), "{screen}");
    let said = "api ends before it can be stopped, and is started again";
    assert!(run.text(80, 24).contains(said));
    assert!(
        screen.contains("is started again: ⌫ removes it"),
        "{screen}"
    );
}

/// What a key is answered with takes the place of an older refusal.
#[test]
fn a_newer_answer_replaces_a_refusal() {
    let mut run = Run::opened(awake(), containers());
    run.model.size = Some((80, 24));
    run.send(Msg::Refused("no".into()));
    run.keys("6");
    assert!(run.text(80, 24).contains("sorted by"));
}

/// The volume that stays of a removed container is named, once the container is gone.
#[test]
fn removing_a_container_names_the_unnamed_volume_that_stays() {
    let mut run = Run::opened(
        awake(),
        vec![container(
            "db",
            "exited",
            &[],
            serde_json::json!({"exit_code": 0}),
        )],
    );
    let name = "6bb942bdb3cc".to_owned() + &"0".repeat(52);
    run.model.known.volumes = vec![
        serde_json::from_value(serde_json::json!({
            "name": name, "bytes": 39_000_000, "used_by": [id("db")], "anonymous": true,
        }))
        .unwrap(),
    ];
    run.keys("\x7fy");
    assert!(!run.text(120, 40).contains("stays"));
    run.send(event(EventKind::ContainerRemoved { id: id("db") }));
    let screen = run.text(120, 40);
    let said =
        "db's unnamed volume 6bb942bdb3cc stays, with 37 MB. Remove it: dzc volume rm 6bb942bdb3cc";
    assert!(screen.contains(said), "{screen}");
}
