#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day};
use doze_containers_client::control::{ContainerPhase, StatsView};

const MB: u64 = 1 << 20;

fn id(e: &EngineState, name: &str) -> String {
    e.containers
        .iter()
        .find(|c| c.name == name)
        .unwrap()
        .id
        .clone()
}

fn sample(id: &str, mb: u64, cpu: f64, net: Option<(u64, u64)>) -> StatsView {
    StatsView {
        footprint_bytes: None,
        containers: vec![ContainerStatsView {
            id: id.to_owned(),
            memory_bytes: mb * MB,
            cpu_usec: 0,
            cpu_percent: Some(cpu),
            pids: 3,
            net_rx_bytes: net.map(|n| n.0),
            net_tx_bytes: net.map(|n| n.1),
        }],
    }
}

/// A fresh day with no readings kept, then `n` samples of happy_kare two seconds apart, the last at `NOW`.
fn sampled(n: u64, each: impl Fn(u64) -> (u64, f64, Option<(u64, u64)>)) -> EngineState {
    let mut e = day();
    e.history = History::default();
    let who = id(&e, "happy_kare");
    for i in 0..n {
        let (mb, cpu, net) = each(i);
        e.measured(&sample(&who, mb, cpu, net), NOW - (n - 1 - i) * 2_000);
    }
    e
}

#[test]
fn the_history_keeps_the_last_minute_and_one_reading_before_it() {
    let e = sampled(45, |i| (10 + i, 1.0, None));
    let rs = e.history.of(&id(&e, "happy_kare"));
    assert_eq!(
        rs.len(),
        31,
        "30 two seconds apart, and the one at the minute's edge"
    );
    assert_eq!(rs.first().unwrap().at_ms, NOW - SPAN_MS);
    assert_eq!(rs.last().unwrap().at_ms, NOW);
    let mut h = History::default();
    let s = sample("x", 1, 1.0, None);
    for at in [5_000, 5_000, 4_000] {
        h.push(&s.containers[0], at);
    }
    assert_eq!(
        h.of("x").len(),
        1,
        "a sample at the same time or older replaces"
    );
    h.forget("x");
    assert!(h.of("x").is_empty());
}

#[test]
fn one_reading_is_no_chart() {
    assert!(charts(&sampled(1, |_| (9, 1.0, None)), "happy_kare", NOW).is_empty());
    let mut e = sampled(0, |_| (9, 1.0, None));
    assert!(charts(&e, "happy_kare", NOW).is_empty());
    e = sampled(3, |_| (9, 1.0, None));
    assert!(charts(&e, "no such", NOW).is_empty());
}

#[test]
fn each_chart_says_now_its_peak_and_when_each_reading_was_taken() {
    let e = sampled(4, |i| {
        (
            [9, 14, 12, 11][i as usize],
            [0.4, 12.0, 3.0, 2.5][i as usize],
            None,
        )
    });
    let c = charts(&e, "happy_kare", NOW + 5_000);
    let keys: Vec<&str> = c.iter().map(|(k, _)| *k).collect();
    assert_eq!(
        keys,
        ["Memory", "CPU"],
        "no network when the engine does not count it"
    );
    let (mem, cpu) = (&c[0].1, &c[1].1);
    assert_eq!(
        (mem.now.as_str(), mem.sub.as_str()),
        ("11 MB", "peak 14 MB")
    );
    assert_eq!(
        (cpu.now.as_str(), cpu.sub.as_str()),
        ("2.5%", "peak 12% · of one CPU")
    );
    assert_eq!(cpu.ago, ["11s ago", "9s ago", "7s ago", "5s ago"]);
    assert_eq!(mem.span, "minute");
    assert_eq!(
        charts(&e, "happy_kare", NOW)[0].1.ago.last().unwrap(),
        "now"
    );
}

#[test]
fn the_network_is_its_rate_between_readings() {
    let e = sampled(4, |i| (9, 1.0, Some((1_000 * i, 3_000 * i))));
    let c = charts(&e, "happy_kare", NOW);
    let (k, net) = &c[2];
    assert_eq!(*k, "Network");
    assert_eq!(
        net.points,
        [2_000.0, 2_000.0, 2_000.0],
        "4000 bytes each 2 s"
    );
    assert_eq!(net.now, "2.0 KB/s");
    assert_eq!(net.sub, "peak 2.0 KB/s · in and out");
}

#[test]
fn an_asleep_container_keeps_its_last_minute_awake_and_says_so() {
    let mut e = sampled(5, |i| (9 + i, 1.0, None));
    e.containers
        .iter_mut()
        .find(|c| c.name == "happy_kare")
        .unwrap()
        .phase = ContainerPhase::Asleep;
    let later = NOW + 2 * 3_600_000;
    let c = charts(&e, "happy_kare", later);
    assert_eq!(c[0].1.now, "13 MB", "its last figure");
    assert_eq!(c[0].1.span, "minute it was awake");
    assert_eq!(c[0].1.ago.last().unwrap(), "2h ago");
}

#[test]
fn figures_read_as_the_page_writes_them() {
    assert_eq!(percent(0.42), "0.4%");
    assert_eq!(percent(12.4), "12%");
    assert_eq!(percent(f64::NAN), "0.0%");
    assert_eq!(rate(5_440.0), "5.3 KB/s");
    assert_eq!(rate(-1.0), "0 B/s");
}
