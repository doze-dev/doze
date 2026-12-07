//! The storyboard's machine as engine state: the same containers, images and volumes the boards draw, for the
//! view-models' tests here and for the app's shots (`doze-app shot --engine <name>`), so both show one world.

use super::state::{EngineState, Reach};
use doze_containers_client::control::{ContainerPhase, ContainerView, EngineView, VmPhase};
use serde_json::{Value, json};

/// The fixtures' "now": 11 October 2026, 14:04:40 UTC, the moment the app's fixture clock starts from, so a shot
/// reads `up 41m` as a test does.
pub const NOW: u64 = 1_791_727_480_000;
const MIN: u64 = 60_000;
const MB: u64 = 1 << 20;

/// The person's home, so a project's folder is under it and reads `~/code/blog` as a stack's does.
fn home() -> String {
    doze_display::home().unwrap_or_else(|| "/Users/you".to_owned())
}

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
    phase: ContainerPhase,
    port: u16,
    mem_mb: u64,
    project: Option<&'static str>,
    stack: Option<&'static str>,
}

fn container(c: &C) -> Option<ContainerView> {
    let asleep = c.phase == ContainerPhase::Asleep;
    let mut labels = serde_json::Map::new();
    if let Some(p) = c.project {
        labels.insert("com.docker.compose.project".into(), json!(p));
        labels.insert(
            "com.docker.compose.project.working_dir".into(),
            json!(format!("{}/code/{p}", home())),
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
    } else if c.phase == ContainerPhase::Running {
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
        phase: ContainerPhase::Running,
        port: 3000,
        mem_mb: 118,
        project: Some("blog"),
        stack: None,
    },
    C {
        name: "blog-api-1",
        image: ("blog-api", 7),
        phase: ContainerPhase::Running,
        port: 8081,
        mem_mb: 60,
        project: Some("blog"),
        stack: None,
    },
    C {
        name: "blog-db-1",
        image: ("postgres:17", 2),
        phase: ContainerPhase::Asleep,
        port: 5432,
        mem_mb: 64,
        project: Some("blog"),
        stack: None,
    },
    C {
        name: "search",
        image: ("getmeili/meilisearch:v1.11", 3),
        phase: ContainerPhase::Running,
        port: 7700,
        mem_mb: 9,
        project: None,
        stack: Some("market"),
    },
    C {
        name: "happy_kare",
        image: ("nginx", 4),
        phase: ContainerPhase::Running,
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
            "vm": VmPhase::Awake, "running": 4, "version": "0.1.2", "footprint_bytes": 1_181_116_006u64,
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
                phase: ContainerPhase::Asleep,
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
            "vm": VmPhase::Asleep, "running": 0, "version": "0.1.2", "since_ms": NOW - 300 * MIN,
            "wakes_in_ms": 431, "daemon_bytes": 8_283_750, "connect_wakes_in_ms": 702,
        })),
        containers,
        ..EngineState::default()
    }
}

/// Storyboard app-12: four things broken and unused images worth a clean-up.
#[must_use]
pub fn broken() -> EngineState {
    let mut e = day();
    let id_of = |e: &EngineState, name: &str| {
        e.containers
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.id.clone())
            .unwrap_or_default()
    };
    let notices = json!([
        {"code": "host", "kind": "container-keeps-exiting", "subject": id_of(&e, "blog-api-1"), "since_ms": NOW - 40_000,
         "message": "blog-api-1 keeps exiting: exit code 1, 3 times in 40 s", "hint": "last line: \"DATABASE_URL is not set\""},
        {"code": "host", "kind": "port-taken", "subject": id_of(&e, "search"), "since_ms": NOW - 30_000,
         "message": "search did not start: port 7700 is taken by pid 812 (meilisearch, started outside doze)"},
        {"code": "host", "kind": "wake-failed", "since_ms": NOW - 20_000,
         "message": "The containers engine could not wake, at boot: the data folder is not on an APFS disk"},
        {"code": "host", "kind": "pull-failed", "subject": "legacy/billing:5", "since_ms": NOW - 10_000,
         "message": "Pulling legacy/billing:5 failed: the registry wants a login; the engine only pulls public images"},
    ]);
    e.standing = read(notices).unwrap_or_default();
    let image = |n: u8, name: &str, arch: &str, days: u64| {
        json!({"digest": digest(n), "references": [name], "platform": {"os": "linux", "architecture": arch},
               "unique_bytes": 438 * MB, "shared_bytes": 0, "pulled_ms": NOW - days * 1440 * MIN})
    };
    e.images = read(json!([
        image(20, "postgres:16", "arm64", 23),
        image(21, "redis:7", "arm64", 9)
    ]))
    .unwrap_or_default();
    e.dry_run = read(json!({
        "dry_run": true, "bytes": 5_476_000_000u64,
        "images": [{"digest": digest(20), "bytes": 2_738_000_000u64}, {"digest": digest(21), "bytes": 2_738_000_000u64}],
    }));
    e
}

/// Storyboard app-02: day one. The engine is installed and asleep, and holds nothing.
#[must_use]
pub fn day_one() -> EngineState {
    EngineState {
        reach: Reach::Connected,
        engine: engine(json!({
            "vm": VmPhase::Asleep, "running": 0, "version": "0.1.2", "daemon_bytes": 8_283_750,
        })),
        ..EngineState::default()
    }
}

/// The fixture a shot names (`doze-app shot --engine NAME`).
#[must_use]
pub fn named(name: &str) -> Option<EngineState> {
    match name {
        "day" => Some(day()),
        "evening" => Some(evening()),
        "broken" => Some(broken()),
        "day-one" => Some(day_one()),
        _ => None,
    }
}
