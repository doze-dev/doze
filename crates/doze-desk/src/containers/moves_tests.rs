#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
//! Each move, frame by frame, as the app draws it: a container's tile (its state word and
//! why) or the engine's line, at the frame's time.

use super::*;
use crate::containers::fixtures::NOW;
use crate::containers::tab::containers;
use doze_containers_view::Os;
use doze_containers_view::machine::{self, Seen};

/// The tile of `name` at frame `k` of move `n`: `asleep · wakes on a connection`.
fn tile(n: u8, k: usize, name: &str) -> String {
    let e = at(n, k, NOW).unwrap();
    let page = containers(&e, true, NOW);
    let r = page
        .groups
        .iter()
        .flat_map(|g| g.rows.iter())
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("move {n} frame {k}: no {name}"));
    if r.because.is_empty() {
        r.look.word.to_owned()
    } else {
        format!("{} · {}", r.look.word, r.because)
    }
}

/// The engine's line at frame `k` of move `n`, as Home's machine line and the Engine page say it.
fn line(n: u8, k: usize) -> String {
    let e = at(n, k, NOW).unwrap();
    let v = e.engine.as_ref().unwrap();
    machine::line(
        v,
        &Seen {
            now_ms: NOW,
            waking_for_ms: e.waking_since_ms.map(|t| NOW.saturating_sub(t)),
            os: Os::Mac,
        },
    )
    .text
}

fn frames(n: u8) -> usize {
    script(n).unwrap().1.len()
}

#[test]
fn move_1_a_sleeping_container_is_woken_by_a_connection() {
    let said: Vec<String> = (0..frames(1)).map(|k| tile(1, k, "blog-db-1")).collect();
    assert_eq!(
        said,
        [
            "asleep · wakes on a connection",
            "waking · a connection is waiting",
            "awake · woken by a connection · 702 ms",
            "awake · 1 connection",
            // Its project's containers sleep together: the other two are in use, so nothing counts down.
            "awake · kept awake by blog-web-1 and blog-api-1, which are in use",
        ]
    );
    // The wake itself is kept on the container: its page says "a connection to :5432, in 702 ms".
    let e = at(1, 2, NOW).unwrap();
    let db = e.containers.iter().find(|c| c.name == "blog-db-1").unwrap();
    assert_eq!(db.last_wake.as_ref().unwrap().took_ms, 702);
}

#[test]
fn move_2_a_container_falls_asleep_frozen_first() {
    let said: Vec<String> = (0..frames(2)).map(|k| tile(2, k, "blog-db-1")).collect();
    assert_eq!(
        said,
        [
            "awake · sleeps after 5m idle",
            "dozing · frozen · wakes at once",
            "asleep · wakes on a connection",
        ]
    );
    let e = at(2, 2, NOW).unwrap();
    let page = containers(&e, true, NOW);
    let db = page.groups[0]
        .rows
        .iter()
        .find(|r| r.name == "blog-db-1")
        .unwrap();
    assert_eq!(db.mem, "64 MB when it slept", "what it held as it slept");
}

#[test]
fn move_3_the_engine_wakes_from_cold_step_by_step() {
    let said: Vec<String> = (0..frames(3)).map(|k| line(3, k)).collect();
    assert_eq!(
        said,
        [
            "asleep 5h · 7.9 MB · wakes in about 0.4 s",
            "waking · boot",
            "waking · agent",
            "waking · mounts",
            "awake · woke in 431 ms",
        ]
    );
}

#[test]
fn move_6_the_engine_goes_back_to_sleep_after_its_warm_window() {
    let said: Vec<String> = (0..frames(6)).map(|k| line(6, k)).collect();
    assert_eq!(
        said,
        [
            "awake · empty · sleeps in 30:00",
            "awake · empty · sleeps in 0:01",
            "stopping",
            "asleep 0s · 7.9 MB · wakes in about 0.4 s",
            "asleep 0s · the Mac was short of memory",
        ]
    );
}

#[test]
fn move_7_sleep_now_stops_what_runs_and_says_stopped_not_asleep() {
    assert_eq!(line(7, 1), "stopping · 4 containers");
    assert_eq!(line(7, 2), "asleep 0s · put to sleep by the app");
    // Stopped, so nothing wakes it, and by whom as the engine says it: the app (it does not tell Sleep now apart).
    assert_eq!(tile(7, 2, "happy_kare"), "stopped · by the app");
    assert_eq!(tile(7, 2, "blog-db-1"), "asleep · wakes on a connection");
}

#[test]
fn move_8_a_wake_that_fails_says_where_at_once_and_the_tiles_say_why() {
    assert_eq!(line(8, 0), "waking · boot");
    assert_eq!(line(8, 1), "could not wake · at boot");
    assert_eq!(
        tile(8, 1, "blog-db-1"),
        "asleep · cannot wake: the engine is down"
    );
    let e = at(8, 1, NOW).unwrap();
    let items = crate::containers::items(&e, NOW);
    assert_eq!(items[0].title, "The containers engine could not wake");
    let fixes: Vec<&str> = items[0].fixes.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(fixes, ["Engine log", "Try again"]);
}

#[test]
fn a_shot_names_a_frame_and_an_unknown_one_is_nothing() {
    assert!(named_frame("move-3-2", NOW).is_some());
    assert!(
        named_frame("move-4-0", NOW).is_none(),
        "move 4 is a browser's page"
    );
    assert!(named_frame("move-3-9", NOW).is_none());
    assert!(named_frame("day", NOW).is_none());
}
