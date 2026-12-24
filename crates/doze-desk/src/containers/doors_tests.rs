#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::containers::fill;
use crate::containers::fixtures::{NOW, day, day_one, evening};
use crate::library::{Hints, library};
use crate::{StackKey, StackView};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

fn market() -> StackView {
    let mut st = StackView::new(StackKey::new("/Users/you/code/market"));
    st.name = "market".into();
    st.dir = "/Users/you/code/market".into();
    st.running = true;
    st.link.conn = crate::Conn::Live;
    st.instances = Arc::new(
        serde_json::from_value(serde_json::json!([
            {"name": "postgres", "kind": "module", "state": "active", "ram": 84u64 << 20},
            {"name": "storefront", "kind": "app", "state": "active", "ram": 96u64 << 20},
        ]))
        .unwrap(),
    );
    st
}

fn lib(stacks: &[StackView], e: &EngineState) -> Library {
    let now = UNIX_EPOCH + Duration::from_millis(NOW);
    let mut lib = library(stacks, &|_| None, Hints::default(), now);
    fill(&mut lib, e, NOW);
    lib
}

#[test]
fn each_door_says_what_it_holds_and_what_its_figure_is() {
    let e = day();
    let d = doors(&lib(&[market()], &e), &e);
    assert_eq!(d.stacks.title, "Stacks");
    assert_eq!(d.stacks.line, "1 stack · 1 up");
    assert_eq!(
        (d.stacks.what.as_str(), d.stacks.figure.as_str()),
        ("resident", "180 MB")
    );
    assert_eq!(d.containers.line, "5 containers · 4 awake · 1 asleep");
    assert_eq!(
        (d.containers.what.as_str(), d.containers.figure.as_str()),
        ("engine awake", "1.1 GB")
    );
    let share = d.share.unwrap();
    assert!(share > 0.1 && share < 0.2, "{share}");
}

/// The engine's VM holds a stack's containers too: counted there, and not again as the stacks'.
#[test]
fn a_stacks_container_is_counted_once() {
    let e = day();
    let mut st = market();
    let mut insts = (*st.instances).clone();
    insts.push(
        serde_json::from_value(serde_json::json!(
            {"name": "search", "kind": "container", "state": "active", "ram": 900u64 << 20}
        ))
        .unwrap(),
    );
    st.instances = Arc::new(insts);
    let (with, without) = (lib(&[st], &e), lib(&[market()], &e));
    assert_eq!(doors(&with, &e).stacks.figure, "180 MB");
    assert_eq!(doors(&with, &e).share, doors(&without, &e).share);
}

#[test]
fn an_asleep_engine_is_said_as_asleep_with_its_daemons_memory_never_the_vms() {
    let e = evening();
    let d = doors(&lib(&[market()], &e), &e);
    assert_eq!(d.containers.what, "engine asleep");
    assert_eq!(d.containers.figure, "7.9 MB");
    assert_eq!(d.containers.line, "3 containers · all asleep");
}

#[test]
fn day_one_has_no_figures_and_an_empty_bar_opens_on_stacks() {
    let e = EngineState::default();
    let l = lib(&[], &e);
    let d = doors(&l, &e);
    assert_eq!(d.stacks.line, "no stacks yet");
    assert!(d.stacks.figure.is_empty());
    assert_eq!(d.containers.line, "none yet");
    assert_eq!(d.containers.what, "engine not running");
    assert_eq!(d.share, None);
    assert_eq!(first(&l, &e), Door::Stacks);
    let asleep = day_one();
    assert_eq!(
        doors(&lib(&[], &asleep), &asleep).containers.what,
        "engine asleep"
    );
}

#[test]
fn with_no_stack_and_some_containers_home_opens_on_containers() {
    let e = day();
    assert_eq!(first(&lib(&[], &e), &e), Door::Containers);
    assert_eq!(first(&lib(&[market()], &e), &e), Door::Stacks);
    for d in [Door::Stacks, Door::Containers] {
        assert_eq!(Door::parse(d.word()), Some(d));
    }
    assert_eq!(Door::parse("home"), None);
}

#[test]
fn the_split_says_each_side_and_what_its_figure_is() {
    let e = day();
    let d = doors(&lib(&[market()], &e), &e);
    assert_eq!(
        split(&d),
        "Stacks 180 MB, resident · Containers 1.1 GB, engine awake"
    );
}
