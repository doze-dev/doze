//! The machine of the shared containers' pictures: those doze's own daemon runs for the stacks that share them, two of
//! them of one image, beside shop's search and a container on its own.

use super::{C, ContainerPhase, EngineState, container, day};

/// One of doze's own daemon's.
const fn held(
    name: &'static str,
    image: (&'static str, u8),
    awake: bool,
    port: u16,
    mem_mb: u64,
) -> C {
    C {
        name,
        image,
        phase: if awake {
            ContainerPhase::Running
        } else {
            ContainerPhase::Asleep
        },
        port,
        mem_mb,
        project: None,
        stack: Some(doze_projects::shared::NAME),
    }
}

const HELD: [C; 7] = [
    held("postgres-18", ("postgres:18", 11), true, 5432, 64),
    held("analytics", ("postgres:18", 11), true, 5433, 41),
    held("valkey-9", ("valkey/valkey:9", 12), false, 6379, 5),
    held("rabbitmq-4", ("rabbitmq:4", 13), true, 5672, 128),
    held("mysql-8", ("mysql:8", 14), false, 3306, 5),
    C {
        name: "search",
        image: ("getmeili/meilisearch:v1.11", 3),
        phase: ContainerPhase::Running,
        port: 7700,
        mem_mb: 92,
        project: None,
        stack: Some("shop"),
    },
    C {
        name: "nginx",
        image: ("nginx", 4),
        phase: ContainerPhase::Running,
        port: 80,
        mem_mb: 9,
        project: None,
        stack: None,
    },
];

/// `--engine shared`, over the app's fixture `shared`.
#[must_use]
pub fn shared() -> EngineState {
    let mut e = day();
    e.known.containers = HELD.iter().filter_map(container).collect();
    if let Some(own) = e.known.engine.as_mut() {
        own.running = 5;
    }
    // Nothing to clean up: Home is quiet, as the pictures have it.
    e.known.volumes.clear();
    e.known.images.clear();
    e.known.reclaimable = None;
    e.known.notices.clear();
    e
}
