#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day, evening};
use crate::containers::moves;
use doze_containers_client::control::{ContainerStatsView, StatsView};

fn sample(cpu: &[f64]) -> StatsView {
    StatsView {
        footprint_bytes: None,
        containers: cpu
            .iter()
            .enumerate()
            .map(|(i, c)| ContainerStatsView {
                id: format!("c{i}"),
                memory_bytes: 1 << 20,
                cpu_usec: 0,
                cpu_percent: Some(*c),
                pids: 1,
                net_rx_bytes: None,
                net_tx_bytes: None,
            })
            .collect(),
    }
}

#[test]
fn an_awake_engine_says_its_memory_its_containers_cpu_and_its_disk() {
    let mut e = day();
    assert!(e.measured(&sample(&[4.0, 8.5]), 0));
    let v = of(&e, NOW);
    assert_eq!((v.dot, v.state.as_str()), ("g", "awake 41m"));
    assert_eq!(v.note, "sleeps when idle");
    let names: Vec<&str> = v.meters.iter().map(|m| m.k).collect();
    assert_eq!(names, ["VM memory", "Containers' CPU", "Disk"]);
    assert_eq!(v.meters[0].v, "1.1 GB");
    assert_eq!(v.meters[1].v, "12%", "the containers' CPU together");
    assert_eq!(
        v.meters[0].points.len(),
        KEPT,
        "the board's two minutes and this reading"
    );
}

#[test]
fn the_charts_keep_two_minutes_and_no_more() {
    let mut e = day();
    for _ in 0..(KEPT + 7) {
        e.measured(&sample(&[1.0]), 0);
    }
    assert_eq!(e.vm.mem.len(), KEPT);
    assert_eq!(e.vm.cpu.len(), KEPT);
}

#[test]
fn an_asleep_engine_says_what_it_costs_asleep_and_how_long_a_wake_takes() {
    let mut e = evening();
    assert!(
        !e.measured(&sample(&[]), 0),
        "no sample is charted while it sleeps"
    );
    let v = of(&e, NOW);
    assert_eq!((v.dot, v.state.as_str()), ("z", "asleep 5h"));
    assert_eq!(v.note, "wakes in about 0.4 s");
    assert_eq!(v.meters[0].k, "Engine asleep");
    assert_eq!(v.meters[0].v, "7.9 MB");
    assert!(
        v.meters.iter().all(|m| m.k != "Containers' CPU"),
        "no CPU while asleep"
    );
    assert!(
        v.meters.iter().all(|m| m.points.is_empty()),
        "the daemon's bytes are not charted against the VM's"
    );
}

#[test]
fn a_cold_wake_names_each_step() {
    let words: Vec<String> = (0..5)
        .map(|k| of(&moves::at(3, k, NOW).unwrap(), NOW).state)
        .collect();
    assert_eq!(
        words,
        [
            "asleep 5h",
            "waking · boot",
            "waking · agent",
            "waking · mounts",
            "awake 0s"
        ]
    );
    let woke = of(&moves::at(3, 4, NOW).unwrap(), NOW);
    assert_eq!(woke.note, "woke in 431 ms");
}

#[test]
fn a_pull_is_said_while_it_runs_and_for_a_moment_after() {
    let lines: Vec<Option<String>> = (0..4)
        .map(|k| of(&moves::at(5, k, NOW).unwrap(), NOW).pull.map(|p| p.1))
        .collect();
    assert_eq!(
        lines,
        [
            Some("pulling redis:8 · downloading 6 layers, 41 MB".to_owned()),
            Some("pulling redis:8 · 2 of 6 layers".to_owned()),
            Some("pulling redis:8 · 6 of 6, converting".to_owned()),
            Some("redis:8 ready · 41 MB".to_owned()),
        ]
    );
    let later = moves::at(5, 3, NOW).unwrap();
    assert_eq!(of(&later, NOW + PULL_SHOWN_MS + 1).pull, None);
}

#[test]
fn no_engine_says_so_and_counts_nothing() {
    use crate::containers::Reach;
    // (reach, state, note)
    let table = [
        (
            Reach::Unknown,
            "not running",
            "starts when a container is run",
        ),
        (Reach::NoEngine, "not set up", ""),
        (
            Reach::Stopped,
            "not running",
            "starts when a container is run",
        ),
        (Reach::Lost, "not running", "starts when a container is run"),
    ];
    for (reach, state, note) in table {
        let e = EngineState {
            reach,
            ..EngineState::default()
        };
        let v = of(&e, NOW);
        assert_eq!(
            (v.state.as_str(), v.note.as_str()),
            (state, note),
            "{reach:?}"
        );
        assert!(v.meters.is_empty());
        assert_eq!(counts(&e), "");
    }
}

/// Uninstalled on purpose, the Containers screen's corner says so in Home's words, with the day, in place of "not set
/// up"; and Set up is the way on, as with nothing set up.
#[test]
fn an_engine_uninstalled_on_purpose_says_when() {
    let e = crate::containers::fixtures::uninstalled();
    let v = of(&e, NOW);
    assert_eq!(
        (v.state.as_str(), v.note.as_str()),
        ("uninstalled", "you removed it on 2026-12-11")
    );
    assert!(v.meters.is_empty());
    assert!(super::needs_set_up(&e));
    assert!(super::needs_set_up(&crate::containers::fixtures::absent(
        crate::containers::Reach::NoEngine
    )));
    assert!(!super::needs_set_up(&crate::containers::fixtures::absent(
        crate::containers::Reach::Stopped
    )));
}

#[test]
fn a_wake_past_a_second_says_how_long_one_usually_takes() {
    let e = moves::at(3, 1, NOW).unwrap();
    assert_eq!(
        of(&e, NOW).note,
        "",
        "under a second only the mark and a word"
    );
    let slow = of(&e, NOW + machine::WORDS_AFTER_MS);
    assert_eq!(slow.state, "waking · boot");
    assert!(slow.note.starts_with("usually 0.4 s on "), "{}", slow.note);
}
