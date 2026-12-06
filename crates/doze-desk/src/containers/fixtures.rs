//! The storyboard's machine as engine state: the same containers, images and volumes the boards draw, for the
//! view-models' tests here and for the app's shots (`doze-app shot --engine <name>`), so both show one world.

use super::state::{EngineState, Reach};
use doze_containers_client::control::{ContainerView, EngineView};
use serde_json::{Value, json};

/// The boards' "now": 7 December 2026, 14:20 UTC.
pub const NOW: u64 = 1_796_653_200_000;
const MIN: u64 = 60_000;
const MB: u64 = 1 << 20;

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn read<T: serde::de::DeserializeOwned>(v: Value) -> Option<T> {
    serde_json::from_value(v).ok()
}

/// One container of the boards.
struct C {
    name: &'static str,
    image: (&'static str, u8),
    phase: &'static str,
    port: u16,
    mem_mb: u64,
    project: Option<&'static str>,
    stack: Option<&'static str>,
}

fn container(c: &C) -> Option<ContainerView> {
    let asleep = c.phase == "asleep";
    let mut labels = serde_json::Map::new();
    if let Some(p) = c.project {
        labels.insert("com.docker.compose.project".into(), json!(p));
        labels.insert(
            "com.docker.compose.project.working_dir".into(),
            json!(format!("/Users/you/code/{p}")),
        );
        let service = c.name.trim_start_matches(&format!("{p}-"));
        labels.insert(
            "com.docker.compose.service".into(),
            json!(service.trim_end_matches("-1")),
        );
    }
    let v = json!({
        "id": format!("{:0<64}", c.name.replace(['-', '_'], "")),
        "name": c.name, "image": c.image.0, "image_digest": digest(c.image.1),
        "phase": c.phase, "created_ms": NOW - 2 * 1440 * MIN,
        "started_ms": NOW - if c.name == "happy_kare" { 2 } else { 41 } * MIN,
        "request": {"labels": labels, "ports": [{"host_ip": null, "host_port": {"Fixed": c.port}, "container_port": c.port, "protocol": "Tcp"}]},
        "sleep": if c.project.is_some() || c.stack.is_some() { json!({"rule": "after", "idle_secs": 300}) } else { json!({"rule": "default"}) },
    });
    let mut view: ContainerView = read(v)?;
    if asleep {
        view.slept_at_ms = Some(NOW - 125 * MIN);
        view.last_memory_bytes = Some(c.mem_mb * MB);
    } else if c.phase == "running" {
        view.memory_bytes = Some(c.mem_mb * MB);
    }
    if let Some(s) = c.stack {
        view.stack = Some(s.to_owned());
        view.hostname = Some(format!("{}.{s}.doze", c.name));
        view.idle_since_ms = Some(NOW - 48_000);
    }
    Some(view)
}

const BOARD: [C; 5] = [
    C {
        name: "blog-web-1",
        image: ("node:22-alpine", 1),
        phase: "running",
        port: 3000,
        mem_mb: 118,
        project: Some("blog"),
        stack: None,
    },
    C {
        name: "blog-api-1",
        image: ("blog-api", 7),
        phase: "running",
        port: 8081,
        mem_mb: 60,
        project: Some("blog"),
        stack: None,
    },
    C {
        name: "blog-db-1",
        image: ("postgres:17", 2),
        phase: "asleep",
        port: 5432,
        mem_mb: 64,
        project: Some("blog"),
        stack: None,
    },
    C {
        name: "search",
        image: ("getmeili/meilisearch:v1.11", 3),
        phase: "running",
        port: 7700,
        mem_mb: 9,
        project: None,
        stack: Some("market"),
    },
    C {
        name: "happy_kare",
        image: ("nginx", 4),
        phase: "running",
        port: 8080,
        mem_mb: 9,
        project: None,
        stack: None,
    },
];

fn engine(v: Value) -> Option<EngineView> {
    read(v)
}

/// Storyboard app-01: the engine awake for 41 minutes, blog (two awake, one asleep), market's search, happy_kare.
#[must_use]
pub fn day() -> EngineState {
    EngineState {
        reach: Reach::Connected,
        engine: engine(json!({
            "vm": "awake", "running": 4, "version": "0.1.2", "footprint_bytes": 1_181_116_006u64,
            "since_ms": NOW - 41 * MIN, "wakes_in_ms": 431, "warm_bytes": 140 * MB,
            "daemon_bytes": 8_283_750, "connect_wakes_in_ms": 702, "warm_secs": 1800,
        })),
        containers: BOARD.iter().filter_map(container).collect(),
        ..EngineState::default()
    }
}

/// Storyboard app-04: late evening, the engine asleep for five hours and every container outside a stack asleep.
#[must_use]
pub fn evening() -> EngineState {
    let containers = BOARD
        .iter()
        .filter(|c| c.project.is_some())
        .filter_map(|c| {
            container(&C {
                phase: "asleep",
                name: c.name,
                image: c.image,
                port: c.port,
                mem_mb: c.mem_mb,
                project: c.project,
                stack: c.stack,
            })
        })
        .collect();
    EngineState {
        reach: Reach::Connected,
        engine: engine(json!({
            "vm": "asleep", "running": 0, "version": "0.1.2", "since_ms": NOW - 300 * MIN,
            "wakes_in_ms": 431, "daemon_bytes": 8_283_750, "connect_wakes_in_ms": 702,
        })),
        containers,
        ..EngineState::default()
    }
}
