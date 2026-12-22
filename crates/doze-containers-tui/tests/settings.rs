//! The settings screen: read when it opens, stepped and typed in place. Nothing on it wakes or stops anything.
#![allow(clippy::unwrap_used)]
mod support;

use doze_containers_client::control::{Configure, SettingsView};
use doze_containers_tui::{Cmd, Key, Msg};
use serde_json::json;
use support::*;

fn view() -> SettingsView {
    serde_json::from_value(json!({
        "memory_auto_mb": 12288, "memory_host_mb": 16384, "memory_now_mb": 12288,
        "cpus_host": 8, "sized": true,
        "address_pool": "172.17.0.0/12", "address_pool_default": "172.17.0.0/12",
    }))
    .unwrap()
}

fn opened() -> Run {
    let mut run = Run::opened(
        engine(json!({"vm": "awake", "warm_secs": 1800})),
        containers(),
    );
    run.keys(":settings\n");
    assert_eq!(run.asked, [Cmd::ReadSettings]);
    run.asked.clear();
    run.send(Msg::Settings(Box::new(view())));
    run
}

fn memory(mb: u32) -> Cmd {
    Cmd::Configure(Box::new(Configure {
        memory_mb: Some(mb),
        ..Configure::default()
    }))
}

#[test]
fn it_lists_every_setting_with_the_selected_rows_scale() {
    let mut run = opened();
    let text = run.text(100, 24);
    for said in [
        "Memory       up to 12 GB (sized for this machine)",
        "2 GB ━━━━━━━━━━━━━━━━━━━━━━━● 12 GB  [auto]",
        "CPUs         all 8 cores",
        "Stays warm   30 min",
        "Proxy        the system's (it has none)",
        "Addresses    172.17.0.0/12",
        "[ ] change",
        "⏎ type a value",
    ] {
        assert!(text.contains(said), "{said}\n{text}");
    }
    // A row that is typed offers no step.
    run.keys("jjj");
    let text = run.text(100, 24);
    assert!(!text.contains("[ ] change"), "{text}");
    assert!(run.asked.is_empty());
}

#[test]
fn brackets_step_a_row_one_stop_and_stop_at_its_ends() {
    let mut run = opened();
    // The engine's own 12 GB is where a step leaves from: a gigabyte down.
    run.keys("[");
    assert_eq!(run.asked, [memory(11264)]);
    // The engine's own CPUs are every core, past the scale's last stop: nothing is above it.
    run.keys("j]");
    assert_eq!(run.asked.len(), 1, "all is the most");
    run.keys("j]");
    assert_eq!(run.asked.last(), Some(&Cmd::KeepWarm(Some(3600))));
    assert!(run.asked.iter().all(|c| !c.wakes()));
}

#[test]
fn a_value_is_typed_in_place_and_a_wrong_one_says_what_may_be() {
    let mut run = opened();
    run.keys("\n");
    let text = run.text(100, 24);
    assert!(
        text.contains("auto▏") && text.contains("8g, 6144m, or auto"),
        "{text}"
    );
    assert!(text.contains("⏎ keep it"), "{text}");
    for _ in 0..4 {
        run.send(Msg::Key(Key::Backspace));
    }
    // Letters are typed, not keys of the screen: q does not leave.
    run.keys("8q\n");
    let text = run.text(100, 24);
    assert!(text.contains("`8q` is not a size of memory"), "{text}");
    assert!(run.asked.is_empty());
    run.send(Msg::Key(Key::Backspace));
    run.keys("g\n");
    assert_eq!(run.asked, [memory(8192)]);
    // The engine's answer is what the screen then says.
    let mut now = view();
    now.memory_mb = Some(8192);
    now.restart = true;
    run.send(Msg::Settings(Box::new(now)));
    let text = run.text(100, 24);
    assert!(text.contains("Memory       up to 8 GB"), "{text}");
    assert!(text.contains("once it has slept and woken"), "{text}");
}

#[test]
fn esc_leaves_an_edit_then_the_screen_and_unchanged_asks_nothing() {
    let mut run = opened();
    run.keys("\n\n");
    assert!(run.asked.is_empty());
    run.keys("\nx");
    run.send(Msg::Key(Key::Esc));
    assert!(run.text(100, 24).contains("up to 12 GB"));
    assert!(run.asked.is_empty());
    run.send(Msg::Key(Key::Esc));
    assert!(!run.text(100, 24).contains("Stays warm"));
}

#[test]
fn it_reads_again_when_the_engine_sleeps_under_it() {
    let mut run = opened();
    run.send(Msg::Status(
        serde_json::from_value(json!({"vm": "asleep", "running": 0, "version": "0.1.0"})).unwrap(),
    ));
    assert_eq!(run.asked, [Cmd::ReadSettings]);
}

#[test]
fn it_fits_a_narrow_window_without_a_wrapped_line() {
    let run = opened();
    let text = run.text(60, 15);
    assert!(
        text.contains("Memory") && text.contains("Addresses"),
        "{text}"
    );
    assert!(text.lines().all(|l| l.chars().count() <= 60), "{text}");
}
