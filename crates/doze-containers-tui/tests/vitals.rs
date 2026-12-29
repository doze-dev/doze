//! A container's vitals: memory, CPU, network traffic and processes, graphed beside the list and on its details,
//! and what is said where a figure is not known or there is no room for its graph.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::{ContainerStatsView, EventKind, StatsView};
use doze_containers_tui::Msg;
use support::*;

/// One sample of `name`: its memory in MB, its CPU, its processes, and its network counters.
fn sample(
    name: &str,
    mb: u64,
    cpu: Option<f64>,
    pids: u32,
    net: Option<(u64, u64)>,
) -> ContainerStatsView {
    ContainerStatsView {
        id: id(name),
        memory_bytes: mb << 20,
        cpu_usec: 0,
        cpu_percent: cpu,
        pids,
        net_rx_bytes: net.map(|(rx, _)| rx),
        net_tx_bytes: net.map(|(_, tx)| tx),
    }
}

/// A second passes, then `one` is the sample.
fn tell(run: &mut Run, one: ContainerStatsView) {
    run.after(1000);
    run.send(Msg::Stats(StatsView {
        footprint_bytes: None,
        containers: vec![one],
    }));
}

/// The selected container (shop-api-1) sampled `n` times a second apart: memory climbing, CPU in a wave, traffic
/// that grows by more each second, and a process more every tenth sample.
fn watched(n: u32) -> Run {
    let mut run = Run::opened(awake(), containers());
    let (mut rx, mut tx) = (0_u64, 0_u64);
    for i in 0..n {
        let k = u64::from(i);
        rx += 1024 * (k % 12);
        tx += 300 * (k % 7);
        let cpu = (i > 0).then(|| f64::from(i % 9) * 4.5);
        let one = sample("shop-api-1", 60 + k % 30, cpu, 4 + i / 10, Some((rx, tx)));
        tell(&mut run, one);
    }
    run
}

#[test]
fn a_wide_window_graphs_all_four_beside_the_list() {
    let run = watched(40);
    run.assert_screen(
        120,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                                    0.1.0
 3 awake · 1 asleep · 1 failed     memory 69 MB     disk 14 GB (5.7 GB reclaimable)

 ╭────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
 │ 64 MB given back by 1 sleeping container                                                              ● 69 MB held │
 │ ▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
 ╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
 ╭─ Containers ──────────────────────────────────── 5 ─╮ ╭─ shop-api-1 ───────────────────────────────── ● awake 41m ─╮
 │ shop · compose                                      │ │ acme/api:1 · compose project shop · created 1 day ago      │
 │ ● shop-api-1                  awake           69 MB │ │                                                            │
 │   acme/api:1 · api.shop.containers.doze:8080    41m │ │ Awake for 41m.                                             │
 │                                                     │ │                                                            │
 │ · shop-db-1                   asleep        [64 MB] │ │ Connect                                                    │
 │   postgres:17 · db.shop.containers.doze:5432   2h5m │ │ $ nc -vz api.shop.containers.doze 8080                     │
 │                                                     │ │                                                            │
 │ ● shop-web-1                  awake               - │ │ Memory  69 MB                  CPU  13.5%, at most 36.0%   │
 │   node:22-alpine · web.shop.containers.doze     41m │ │ ▆▆▆▆▇▇▇▇▇▇▇▇▇▇▇▇█▅▅▅▅▆▆▆▆▆▆    ▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃ │
 │                                                     │ │                                                            │
 │ on their own                                        │ │ Net  ↓ 3.0 KB/s ↑ 1.2 KB/s     Processes  7, at most 7     │
 │ ✗ build-tmp                   exited (1)          - │ │ ▂▂▂▃▄▅▅▆▆▆▇▁▂▂▃▃▄▄▅▆▇▇▇▁▁▂▃    ▆▆▆▆▆▆▆▇▇▇▇▇▇▇▇▇▇██████████ │
 │   nginx                                          3h │ │                                                            │
 │                                                     │ │ address        api.shop.containers.doze:8080               │
 │ ● happy_kare                  awake               - │ │ published      localhost:8081 → 8080 · this Mac's port →   │
 │   nginx · localhost:8080                         2m │ │                the container's                             │
 │                                                     │ │ sleeps         not by itself · --label                     │
 │                                                     │ │                dev.doze.sleep=<seconds> gives it a rule    │
 │                                                     │ │ memory         69 MB                                       │
 │                                                     │ │ image          acme/api:1                                  │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 │                                                     │ │                                                            │
 ╰─────────────────────────────────────────────────────╯ ╰────────────────────────────────────────────────────────────╯

 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  / filter  : go to  ^k find anything  ? keys  q quit",
    );
}

#[test]
fn a_window_of_eighty_columns_graphs_them_on_the_details() {
    let mut run = watched(40);
    run.model.size = Some((80, 24));
    run.keys("d");
    run.assert_screen(
        80,
        "
 dzc › shop-api-1                                                   ● awake 41m
 acme/api:1 · compose project shop · created 1 day ago
 Awake for 41m.

 Memory  69 MB, at most 89 MB             CPU  13.5% of one CPU, at most 36.0%
 ▅▆▆▆▆▆▆▆▆▆▆▆▆▆▇▇▇▇▇▇▇▇▇▇▇▇█▅▅▅▅▆▆▆▆▆▆    ▃▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃

 Network  3.0 KB/s in · 1.2 KB/s out      Processes  7, at most 7
 ▃▃▄▅▅▅▆▇█▁▂▂▂▃▄▅▅▆▆▆▇▁▂▂▃▃▄▄▅▆▇▇▇▁▁▂▃    ▅▅▅▅▅▅▅▆▆▆▆▆▆▆▆▆▆▇▇▇▇▇▇▇▇▇▇██████████

 address        api.shop.containers.doze:8080
 published      localhost:8081 → 8080 · this Mac's port → the container's
 connect        nc -vz api.shop.containers.doze 8080
 sleeps         not by itself · --label dev.doze.sleep=<seconds> gives it a
                rule
 memory         69 MB
 image          acme/api:1






 l logs  s shell  e env  i full inspect (json)  f files  x stop  esc back",
    );
}

#[test]
fn a_panel_with_no_rows_for_a_graph_says_the_figures_in_words() {
    let run = watched(40);
    run.assert_screen(
        110,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                          0.1.0
 3 awake · 1 asleep · 1 failed     memory 69 MB     disk 14 GB (5.7 GB reclaimable)

 ╭─ Containers ─────────────────────────────────── 5 ─╮ ╭─ shop-api-1 ──────────────────────── ● awake 41m ─╮
 │ shop · compose                                     │ │ acme/api:1 · compose project shop · created 1 day │
 │ ● shop-api-1                 awake           69 MB │ │ ago                                               │
 │   acme/api:1 · api.shop.containers.doze:8080   41m │ │                                                   │
 │ · shop-db-1                  asleep        [64 MB] │ │ Awake for 41m.                                    │
 │   postgres:17 · db.shop.containers.doze:5432  2h5m │ │                                                   │
 │ ● shop-web-1                 awake               - │ │ Connect                                           │
 │   node:22-alpine · web.shop.containers.doze    41m │ │ $ nc -vz api.shop.containers.doze 8080            │
 │ on their own                                       │ │                                                   │
 │ ✗ build-tmp                  exited (1)          - │ │ Memory 69 MB · CPU 13.5% · Net ↓ 3.0 KB/s ↑ 1.2 … │
 │   nginx                                         3h │ │                                                   │
 │                                                    │ │ address        api.shop.containers.doze:8080      │
 ╰─ ↓ 1 more ─────────────────────────────────────────╯ ╰─ d shows the rest ────────────────────────────────╯

 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  : go to  ^k find anything  ? keys  q quit",
    );
}

#[test]
fn a_narrow_window_stands_the_graphs_one_under_another() {
    let mut run = watched(40);
    run.model.size = Some((48, 24));
    run.keys("d");
    run.assert_screen(
        48,
        "
 dzc › shop-api-1                   ● awake 41m
 acme/api:1 · compose project shop · created 1 …
 Awake for 41m.

 Memory  69 MB, at most 89 MB
 ▅▅▅▅▆▆▆▆▆▆▆▆▆▆▆▆▆▇▇▇▇▇▇▇▇▇▇▇▇█▅▅▅▅▆▆▆▆▆▆

 CPU  13.5% of one CPU, at most 36.0%
 ▁▂▃▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃▄▅▆▇█▁▁▂▃

 Network  3.0 KB/s in · 1.2 KB/s out
 ▁▂▃▃▄▅▅▅▆▇█▁▂▂▂▃▄▅▅▆▆▆▇▁▂▂▃▃▄▄▅▆▇▇▇▁▁▂▃

 Processes  7, at most 7
 ▅▅▅▅▅▅▅▅▅▅▆▆▆▆▆▆▆▆▆▆▇▇▇▇▇▇▇▇▇▇██████████

 address        api.shop.containers.doze:8080
 published      localhost:8081 → 8080 · this
                Mac's port → the container's
 connect        nc -vz
                api.shop.containers.doze 8080
 … 5 below · j k scroll

 l logs  s shell  e env  esc back",
    );
}

#[test]
fn no_row_of_the_graphs_is_wider_than_its_panel_at_any_width() {
    let run = watched(120);
    for width in [110_u16, 111, 117, 120, 133, 160, 200] {
        let screen = run.text(width, 40);
        let (at, _) = screen
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains("Memory  "))
            .unwrap();
        // The row of names and the row of bars under it.
        for row in screen.lines().skip(at).take(2) {
            assert_eq!(row.chars().count() + 1, usize::from(width), "{screen}");
            assert!(row.ends_with(" │"), "a blank before the edge: {screen}");
        }
        assert!(!screen.contains('…') || width < 120, "{screen}");
    }
}

#[test]
fn the_first_sample_says_what_it_cannot_yet_know() {
    let run = watched(1);
    let screen = run.text(120, 40);
    assert!(screen.contains("Memory  60 MB"), "{screen}");
    assert!(screen.contains("CPU  after the next sample"), "{screen}");
    assert!(screen.contains("Net  after the next sample"), "{screen}");
    assert!(screen.contains("Processes  4"), "{screen}");
    assert!(!screen.contains("0.0%") && !screen.contains("0 B/s"));
    // Before any sample, that is what is said: not four empty graphs.
    let unsampled = Run::opened(awake(), containers()).text(120, 40);
    assert!(
        unsampled.contains("Vitals  waiting for the first sample"),
        "{unsampled}"
    );
}

#[test]
fn a_container_with_no_network_of_its_own_says_so() {
    let mut run = Run::opened(awake(), containers());
    for n in 0..5 {
        tell(&mut run, sample("shop-api-1", 60, Some(1.0), 3 + n, None));
    }
    let screen = run.text(120, 40);
    assert!(screen.contains("Network  none of its own"), "{screen}");
    assert!(!screen.contains("B/s"), "{screen}");
    // Where its graph has no room, the words say the same.
    let short = run.text(110, 18);
    assert!(short.contains("Net none of its own"), "{short}");
}

#[test]
fn a_rate_is_the_traffic_between_two_samples_over_their_time() {
    let mut run = Run::opened(awake(), containers());
    tell(
        &mut run,
        sample("shop-api-1", 60, None, 3, Some((10_000, 500))),
    );
    // Two seconds on: 4096 more received, 600 more sent.
    run.after(1000);
    tell(
        &mut run,
        sample("shop-api-1", 60, Some(1.0), 3, Some((14_096, 1100))),
    );
    let screen = run.text(160, 40);
    assert!(screen.contains("2.0 KB/s in · 300 B/s out"), "{screen}");
}

#[test]
fn counters_that_go_backwards_start_the_traffic_again() {
    let mut run = watched(20);
    assert!(run.text(160, 40).contains("KB/s in"));
    // Restarted between two samples: its counters begin again from nothing.
    tell(&mut run, sample("shop-api-1", 20, None, 1, Some((120, 80))));
    let screen = run.text(160, 40);
    assert!(
        screen.contains("Network  after the next sample"),
        "{screen}"
    );
    tell(
        &mut run,
        sample("shop-api-1", 20, Some(0.5), 1, Some((1144, 80))),
    );
    let screen = run.text(160, 40);
    assert!(screen.contains("1.0 KB/s in · 0 B/s out"), "{screen}");
    assert!(!screen.contains("TB/s") && !screen.contains("GB/s"));
}

#[test]
fn a_figure_that_is_no_number_is_not_drawn() {
    let mut run = watched(3);
    tell(
        &mut run,
        sample(
            "shop-api-1",
            60,
            Some(f64::NAN),
            4,
            Some((1 << 20, 1 << 20)),
        ),
    );
    tell(
        &mut run,
        sample("shop-api-1", 60, Some(-3.0), 4, Some((1 << 20, 1 << 20))),
    );
    let screen = run.text(160, 40);
    assert!(!screen.contains("NaN") && !screen.contains("-3.0"));
    assert!(screen.contains("CPU  9.0% of one CPU"), "{screen}");
}

#[test]
fn a_container_asleep_or_stopped_is_said_to_be_and_shows_no_zeros() {
    let mut run = watched(20);
    assert!(run.text(120, 40).contains("Memory  "));
    // It falls asleep: what it used while it ran is no longer what it uses.
    let mut api = containers().remove(1);
    api.phase = serde_json::from_value(serde_json::json!("asleep")).unwrap();
    run.send(event(EventKind::Container(Box::new(api.clone()))));
    // A sample taken before it slept and told after it is of nothing that runs.
    tell(
        &mut run,
        sample("shop-api-1", 60, Some(2.0), 4, Some((1, 1))),
    );
    for (width, height) in [(120, 40), (110, 18)] {
        let screen = run.text(width, height);
        assert!(
            screen.contains("Vitals  asleep, so nothing is measured"),
            "{screen}"
        );
        assert!(
            !screen.contains("Memory  ") && !screen.contains("CPU  "),
            "{screen}"
        );
    }
    run.keys("d");
    let details = run.text(80, 24);
    assert!(
        details.contains("Vitals  asleep, so nothing is measured"),
        "{details}"
    );
    run.keys("\x1b");
    api.phase = serde_json::from_value(serde_json::json!("exited")).unwrap();
    run.send(event(EventKind::Container(Box::new(api.clone()))));
    let screen = run.text(120, 40);
    assert!(
        screen.contains("Vitals  stopped, so nothing is measured"),
        "{screen}"
    );
    // Awake again, its graphs start from its own samples: none of the ones from before.
    api.phase = serde_json::from_value(serde_json::json!("running")).unwrap();
    run.send(event(EventKind::Container(Box::new(api))));
    assert!(
        run.text(120, 40)
            .contains("Vitals  waiting for the first sample")
    );
    tell(&mut run, sample("shop-api-1", 20, None, 1, Some((5, 5))));
    let again = run.text(120, 40);
    assert!(again.contains("Memory  20 MB"), "{again}");
}

#[test]
fn a_panel_with_rows_for_some_graphs_drops_the_last_first_and_still_says_them() {
    let run = watched(40);
    run.assert_screen(
        110,
        "
 dzc   ● awake 41m · VM 1.1 GB                                                                          0.1.0
 3 awake · 1 asleep · 1 failed     memory 69 MB     disk 14 GB (5.7 GB reclaimable)
 ╭──────────────────────────────────────────────────────────────────────────────────────────────────────────╮
 │ 64 MB given back by 1 sleeping container                                                    ● 69 MB held │
 │ ▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆▆░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
 ╰──────────────────────────────────────────────────────────────────────────────────────────────────────────╯
 ╭─ Containers ─────────────────────────────────── 5 ─╮ ╭─ shop-api-1 ──────────────────────── ● awake 41m ─╮
 │ shop · compose                                     │ │ acme/api:1 · compose project shop · created 1 day │
 │ ● shop-api-1                 awake           69 MB │ │ ago                                               │
 │   acme/api:1 · api.shop.containers.doze:8080   41m │ │                                                   │
 │                                                    │ │ Awake for 41m.                                    │
 │ · shop-db-1                  asleep        [64 MB] │ │                                                   │
 │   postgres:17 · db.shop.containers.doze:5432  2h5m │ │ Connect                                           │
 │                                                    │ │ $ nc -vz api.shop.containers.doze 8080            │
 │ ● shop-web-1                 awake               - │ │                                                   │
 │   node:22-alpine · web.shop.containers.doze    41m │ │ Memory  69 MB, at most 89 MB                      │
 │                                                    │ │ ▅▅▅▅▆▆▆▆▆▆▆▆▆▆▆▆▆▇▇▇▇▇▇▇▇▇▇▇▇█▅▅▅▅▆▆▆▆▆▆          │
 │ on their own                                       │ │ CPU 13.5% · Net ↓ 3.0 KB/s ↑ 1.2 KB/s · Processe… │
 │ ✗ build-tmp                  exited (1)          - │ │                                                   │
 │   nginx                                         3h │ │ address        api.shop.containers.doze:8080      │
 │                                                    │ │ published      localhost:8081 → 8080 · this       │
 │ ● happy_kare                 awake               - │ │                Mac's port → the container's       │
 │   nginx · localhost:8080                        2m │ │ sleeps         not by itself · --label            │
 ╰────────────────────────────────────────────────────╯ ╰─ d shows the rest ────────────────────────────────╯

 ⏎ how to connect  l logs  s shell  d details  z sleep  x stop  : go to  ^k find anything  ? keys  q quit",
    );
}

/// Samples that waited while a shell had the terminal arrive together. The rate between two of them is over the two
/// seconds between when the engine took them, not the moment the loop handled both: measured by the loop's clock,
/// the second sample made no rate at all, and the next one a rate many times too high.
#[test]
fn a_rate_is_measured_between_the_times_samples_were_taken() {
    let mut run = Run::opened(awake(), containers());
    let at = |at_ms: u64, rx: u64| {
        let mut sample = stats();
        for c in &mut sample.containers {
            (c.net_rx_bytes, c.net_tx_bytes) = (Some(rx), Some(0));
        }
        Msg::Sampled { at_ms, sample }
    };
    // Three samples taken two seconds apart, all handled in the same moment.
    run.send(at(NOW, 1_000));
    run.send(at(NOW + 2_000, 5_000));
    run.send(at(NOW + 4_000, 7_000));
    let h = &run.model.history[&id("shop-web-1")];
    let received: Vec<u64> = h.net.iter().map(|(rx, _)| *rx).collect();
    assert_eq!(received, [2_000, 1_000], "bytes a second between samples");
}
