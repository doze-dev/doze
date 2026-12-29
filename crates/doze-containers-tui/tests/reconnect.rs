//! A new connection, in the model: everything is read anew, for what answers may be another engine.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod support;

use doze_containers_client::control::EventKind;
use doze_containers_tui::{Cmd, Msg};
use support::*;

/// Another engine on the same socket: nothing that was the first one's is left, not its rows and not the question that
/// a yes would have answered to the other.
#[test]
fn what_answers_after_a_loss_is_read_anew() {
    let mut engine = awake();
    engine.seq = Some(7);
    let mut run = Run::opened(engine, containers());
    let step =
        serde_json::json!({"image": "postgres:18", "step": "resolved", "layers": 2, "bytes": 1});
    run.send(event(EventKind::Pull(
        serde_json::from_value(step).unwrap(),
    )));
    run.model.selected = Some(id("build-tmp"));
    run.keys("\x7f");
    assert!(run.model.ask.is_some());
    assert!(run.model.pulling().is_some());
    run.send(Msg::Lost("the engine closed the stream".into()));
    run.keys("\x1br");
    assert_eq!(run.asked.last(), Some(&Cmd::Reconnect));
    run.send(Run::snapshot(awake(), vec![db(MIN)]));
    assert_eq!(run.model.link, doze_containers_tui::Link::Up);
    let names = run.model.containers.iter().map(|c| c.name.as_str());
    assert_eq!(names.collect::<Vec<_>>(), ["shop-db-1"]);
    assert!(run.model.ask.is_none() && run.model.pulling().is_none());
}
