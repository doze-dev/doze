//! A reconnect, in the model: `r` asks to follow from the event the model expects next; a resumed stream reads
//! nothing again (the edge's `Client::follow` is held in doze-desk's tests/engine_resume.rs).
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod support;

use doze_containers_client::control::{ContainerPhase, EventKind};
use doze_containers_tui::{Cmd, Msg};
use support::*;

/// A reconnect resumes from where the model left: `r` asks to follow from the event it expects next, and a resumed
/// stream brings the engine back on screen with what was known, read nothing again; the events go on from there.
#[test]
fn a_reconnect_resumes_from_the_next_event_expected() {
    let mut engine = awake();
    engine.seq = Some(7);
    let mut run = Run::opened(engine, world());
    assert_eq!(run.model.next, Some(7), "from the snapshot's number");
    let mut db = world().into_iter().find(|c| c.name == "shop-db-1").unwrap();
    db.phase = ContainerPhase::Exited;
    run.send(Msg::Event(doze_containers_client::control::Event {
        seq: 9,
        at_ms: NOW,
        kind: EventKind::Container(Box::new(db.clone())),
    }));
    run.send(Msg::Lost("the engine closed the stream".into()));
    run.keys("r");
    assert_eq!(run.asked.last(), Some(&Cmd::Reconnect(Some(10))));
    run.send(Msg::Resumed);
    assert_eq!(run.model.link, doze_containers_tui::Link::Up);
    let kept = run.model.containers.iter().find(|c| c.id == db.id).unwrap();
    assert_eq!(kept.phase, ContainerPhase::Exited, "what was known stays");
}
