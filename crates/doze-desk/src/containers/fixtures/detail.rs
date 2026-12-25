//! What the boards' containers were asked to be (command, environment, mounts, restart, compose file) and the last
//! minute of their meters, so a container page's Overview shows its details and live charts in a shot as in a test.

use super::{MB, NOW, home, read};
use crate::containers::state::EngineState;
use crate::containers::vitals::{KEPT, VmSeries};
use doze_containers_client::control::ContainerStatsView;
use doze_containers_view::Container;
use serde_json::json;

/// The corner's last two minutes on the board's day: memory near 1.1 GB, the containers' CPU in short bursts.
pub(super) fn board_minutes() -> VmSeries {
    let mut s = VmSeries::default();
    for i in 0..(KEPT - 1) {
        let burst = if i % 13 < 3 { 24.0 } else { 0.0 };
        #[allow(clippy::cast_precision_loss)] // WHY: a fixture's figures, far under 2^53
        s.push(
            1_120.0 * MB as f64 + wave(i) * 60.0 * MB as f64,
            4.0 + wave(i) * 6.0 + burst,
        );
    }
    s
}

fn wave(i: usize) -> f64 {
    [0.0, 0.4, 1.0, 0.7, 0.2, 0.0, 0.1, 0.3]
        .get(i % 8)
        .copied()
        .unwrap_or(0.0)
}

fn asked(c: &mut Container) {
    if let Some(p) = c.request.labels.get("com.docker.compose.project").cloned() {
        c.request.labels.insert(
            "com.docker.compose.project.config_files".into(),
            format!("{}/code/{p}/compose.yaml", home()),
        );
    }
    if c.name != "blog-api-1" {
        return;
    }
    c.request.command = Some(vec!["node".into(), "dist/server.js".into()]);
    c.request.env = [
        "NODE_ENV=production",
        "PORT=8081",
        "DATABASE_URL=postgres://blog:hunter2@db:5432/blog",
        "JWT_SECRET=4f9c1e7a2b",
        "LOG_LEVEL=info",
    ]
    .map(str::to_owned)
    .to_vec();
    c.request.restart = read(json!("UnlessStopped")).unwrap_or_default();
    c.request.mounts.extend(read(
        json!({"Bind": {"source": format!("{}/code/blog/api", home()),
        "target": "/app", "read_only": false, "propagation": null}}),
    ));
}

/// The last minute of `id`'s meters, two seconds apart, ending at `end`: memory around `mb`, CPU in bursts, and the
/// network counted when `net`.
fn minute(e: &mut EngineState, id: &str, (mb, cpu, net): (u64, f64, bool), end: u64) {
    let (mut rx, mut tx) = (5_440u64, 9_286u64);
    for i in 0..31u64 {
        let w = wave(usize::try_from(i).unwrap_or(0));
        let wi = wave(usize::try_from(i * 3 + 1).unwrap_or(0));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // WHY: a fixture's small figures
        let (din, dout) = ((600.0 + wi * 9_000.0) as u64, (300.0 + w * 2_400.0) as u64);
        rx += din;
        tx += dout;
        let burst = if i % 11 < 2 { 6.0 } else { 0.0 };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )] // WHY: a fixture's small figures
        let s = ContainerStatsView {
            id: id.to_owned(),
            memory_bytes: mb * MB + (w * 6.0 * MB as f64) as u64,
            cpu_usec: 0,
            cpu_percent: Some(cpu * (0.5 + w) + burst),
            pids: 4,
            net_rx_bytes: net.then_some(rx),
            net_tx_bytes: net.then_some(tx),
        };
        e.history.push(&s, end - (30 - i) * 2_000);
    }
}

/// Dresses the day's containers: what they were asked to be, and their last minute of meters.
pub(super) fn dress(e: &mut EngineState) {
    e.containers.iter_mut().for_each(asked);
    let ids: Vec<(String, String, Option<u64>)> = e
        .containers
        .iter()
        .map(|c| (c.name.clone(), c.id.clone(), c.slept_at_ms))
        .collect();
    for (name, id, slept) in ids {
        let how = match name.as_str() {
            "blog-api-1" => (58, 3.0, true),
            "blog-web-1" => (112, 2.0, true),
            "blog-db-1" => (60, 1.0, true),
            "happy_kare" => (8, 0.3, true),
            _ => continue,
        };
        minute(e, &id, how, slept.unwrap_or(NOW));
    }
}
