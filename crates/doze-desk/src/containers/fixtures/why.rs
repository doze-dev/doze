//! The day, with three containers that stopped for a reason the app can say (`doze-app shot --engine why`): a
//! Postgres started with no password, blog-worker-1 with no `DATABASE_URL`, and search whose port another program
//! holds.

use super::super::state::EngineState;
use super::{NOW, day, read};
use doze_containers_client::control::ContainerPhase;
use serde_json::json;

/// Postgres's own message when it has no password (docker-library/postgres `docker-entrypoint.sh`).
const POSTGRES: [&str; 9] = [
    "Error: Database is uninitialized and superuser password is not specified.",
    "       You must specify POSTGRES_PASSWORD to a non-empty value for the",
    "       superuser. For example, \"-e POSTGRES_PASSWORD=password\" on \"docker run\".",
    "",
    "       You may also use \"POSTGRES_HOST_AUTH_METHOD=trust\" to allow all",
    "       connections without a password. This is *not* recommended.",
    "",
    "       See PostgreSQL documentation about \"trust\":",
    "       https://www.postgresql.org/docs/current/auth-trust.html",
];

/// The kept log of a container of this board, as the engine sends it (its time in front); `None` for the others.
#[must_use]
pub fn log(name: &str) -> Option<Vec<String>> {
    let stamp = |l: &str| format!("2026-10-11T14:03:12.000000000Z {l}");
    match name {
        "pg" => Some(POSTGRES.iter().map(|l| stamp(l)).collect()),
        "blog-worker-1" => Some(
            [
                "> blog-worker@1.4.0 start",
                "> node dist/worker.js",
                "Error: DATABASE_URL is not set",
                "    at config (/app/dist/config.js:12:11)",
            ]
            .iter()
            .map(|l| stamp(l))
            .collect(),
        ),
        _ => None,
    }
}

/// The board.
#[must_use]
pub fn why() -> EngineState {
    let mut e = day();
    let mut pg = e
        .containers
        .iter()
        .find(|c| c.name == "happy_kare")
        .cloned();
    let mut worker = e
        .containers
        .iter()
        .find(|c| c.name == "blog-api-1")
        .cloned();
    if let Some(c) = e.containers.iter_mut().find(|c| c.name == "search") {
        c.phase = ContainerPhase::Created;
        c.memory_bytes = None;
    }
    if let Some(c) = &mut pg {
        c.name = "pg".into();
        c.id = format!("{:0<64}", "pg");
        c.image = "postgres:17".into();
        c.phase = ContainerPhase::Exited;
        c.exit_code = Some(1);
        c.memory_bytes = None;
        c.names.clear();
        c.hostname = None;
        c.request.ports.clear();
    }
    if let Some(c) = &mut worker {
        c.name = "blog-worker-1".into();
        c.id = format!("{:0<64}", "blogworker1");
        c.image = "blog-worker".into();
        c.request
            .labels
            .insert("com.docker.compose.service".into(), "worker".into());
        c.phase = ContainerPhase::Exited;
        c.exit_code = Some(1);
        c.memory_bytes = None;
        c.names.clear();
        c.hostname = None;
        c.request.ports.clear();
    }
    e.containers.extend(pg);
    e.containers.extend(worker);
    let search = e
        .containers
        .iter()
        .find(|c| c.name == "search")
        .map(|c| c.id.clone())
        .unwrap_or_default();
    e.standing = read(json!([
        {"code": "host", "kind": "port-taken", "subject": search, "since_ms": NOW - 30_000,
         "message": "search did not start: port 7700 is taken by pid 812 (meilisearch, started outside doze)",
         "details": {"port": "7700", "holder_pid": "812", "holder_name": "meilisearch"}},
    ]))
    .unwrap_or_default();
    e
}
