//! The machine of the shared containers' pictures: the one postgres and the one valkey two stacks share, held for
//! doze's own daemon, beside shop's search and a container on its own.

use super::{C, ContainerPhase, EngineState, container, day};

const HELD: [C; 4] = [
    C {
        name: "postgres-18",
        image: ("postgres:18", 11),
        phase: ContainerPhase::Running,
        port: 5432,
        mem_mb: 64,
        project: None,
        stack: Some(doze_projects::shared::NAME),
    },
    C {
        name: "valkey-9",
        image: ("valkey/valkey:9", 12),
        phase: ContainerPhase::Asleep,
        port: 6379,
        mem_mb: 5,
        project: None,
        stack: Some(doze_projects::shared::NAME),
    },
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
        own.running = 3;
    }
    // Nothing to clean up: Home is quiet, as the pictures have it.
    e.known.volumes.clear();
    e.known.images.clear();
    e.known.reclaimable = None;
    e.known.notices.clear();
    e
}
