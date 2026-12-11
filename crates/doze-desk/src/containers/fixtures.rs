//! The storyboard's machine as engine state: the same containers, images and volumes the boards draw, for the
//! view-models' tests here and for the app's shots (`doze-app shot --engine <name>`), so both show one world.

use super::state::{EngineState, Reach};
use doze_containers_client::control::{ContainerPhase, ContainerView, EngineView, VmPhase};
use serde_json::{Value, json};

pub mod long_log;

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

#[path = "fixtures_stack.rs"]
mod stack;
pub use stack::post_mail;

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
    if let Some(p) = c.project
        && let Some(n) = read(json!({"Named": format!("{p}_default")}))
    {
        view.request.network_mode = n;
    }
    if let Some((name, target)) = volume_of(c.name) {
        view.request
            .mounts
            .extend(read(json!({"Volume": {"name": name, "target": target,
            "read_only": false, "nocopy": false, "subpath": null}})));
    }
    // A container on its own is named by the engine (`<name>.containers.doze`); a stack's by its stack (above).
    // A Compose service is named `<service>.<project>.containers.doze`, answering on its own port.
    if let Some(p) = c.project {
        let service = c
            .name
            .trim_start_matches(&format!("{p}-"))
            .trim_end_matches("-1");
        view.names =
            read(json!([{"host": format!("{service}.{p}.containers.doze"), "ports": [c.port]}]))
                .unwrap_or_default();
    }
    if c.name == "happy_kare" {
        view.names =
            read(json!([{"host": "happy-kare.containers.doze", "port": 80, "https": false}]))
                .unwrap_or_default();
    }
    if c.name == "blog-db-1" {
        view.wakes = 7;
        view.health = Some("healthy".to_owned());
        view.last_wake = read(json!({"cause": "published port 5432", "took_ms": 702,
            "stages": [["engine", 431], ["container", 271]], "at_ms": NOW - 170 * MIN}));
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
            "last_wake": {"cause": format!("docker: POST /containers/{:0<64}/start", "blogweb1"), "took_ms": 431,
                "stages": [["boot", 210], ["agent", 120], ["mounts", 101]], "at_ms": NOW - 41 * MIN},
        })),
        containers: BOARD.iter().filter_map(container).collect(),
        vm: board_minutes(),
        ..shelf()
    }
}

/// The corner's last two minutes on the board's day: memory near 1.1 GB, the containers' CPU in short bursts.
fn board_minutes() -> super::vitals::VmSeries {
    let mut s = super::vitals::VmSeries::default();
    for i in 0..(super::vitals::KEPT - 1) {
        let wave = [0.0, 0.4, 1.0, 0.7, 0.2, 0.0, 0.1, 0.3]
            .get(i % 8)
            .copied()
            .unwrap_or(0.0);
        let burst = if i % 13 < 3 { 24.0 } else { 0.0 };
        #[allow(clippy::cast_precision_loss)] // WHY: a fixture's figures, far under 2^53
        s.push(
            1_120.0 * MB as f64 + wave * 60.0 * MB as f64,
            4.0 + wave * 6.0 + burst,
        );
    }
    s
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
         "message": "Pulling legacy/billing:5 failed: docker.io wants a login, or has no such repository", "hint": "run `docker login`, then try again"},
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

/// The engine awake and holding nothing: the minutes after its last container was removed.
#[must_use]
pub fn awake_empty() -> EngineState {
    EngineState {
        reach: Reach::Connected,
        engine: engine(json!({
            "vm": VmPhase::Awake, "running": 0, "version": "0.1.2", "footprint_bytes": 214 * MB,
            "since_ms": NOW - 3 * MIN, "sleeps_at_ms": NOW + 27 * MIN, "daemon_bytes": 8_283_750,
        })),
        ..EngineState::default()
    }
}

/// Nothing answers at the engine's socket: `Reach::NoEngine` (no engine set up) or `Reach::Stopped` (set up, its
/// daemon not running).
#[must_use]
pub fn absent(reach: Reach) -> EngineState {
    EngineState {
        reach,
        ..EngineState::default()
    }
}

/// The engine uninstalled on purpose (`doze containers uninstall`) on 2026-12-11: nothing answers, no socket, and the
/// note in its install record.
#[must_use]
pub fn uninstalled() -> EngineState {
    EngineState {
        uninstalled: Some(doze_containers_client::uninstalled::Uninstalled {
            at_ms: 1_796_947_200_000,
            by: "doze".to_owned(),
        }),
        ..absent(Reach::NoEngine)
    }
}

/// The day, with blog-api-1 exited (code 1) and shown with the stopped: "Clear 1 exited", a stopped row.
#[must_use]
pub fn stopped() -> EngineState {
    let mut e = day();
    if let Some(c) = e.containers.iter_mut().find(|c| c.name == "blog-api-1") {
        c.phase = ContainerPhase::Exited;
        c.exit_code = Some(1);
        c.memory_bytes = None;
    }
    e
}

/// The fixture a shot names (`doze-app shot --engine NAME`).
#[must_use]
pub fn named(name: &str) -> Option<EngineState> {
    match name {
        "day" => Some(day()),
        "evening" => Some(evening()),
        "broken" => Some(broken()),
        "day-one" => Some(day_one()),
        "exited" => Some(stopped()),
        "awake-empty" => Some(awake_empty()),
        "no-engine" => Some(absent(Reach::NoEngine)),
        "engine-stopped" => Some(absent(Reach::Stopped)),
        "engine-uninstalled" => Some(uninstalled()),
        other => stack::named(other).or_else(|| super::moves::named_frame(other, NOW)),
    }
}

/// The volume a container of the boards mounts, and where.
fn volume_of(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "blog-db-1" => Some(("blog_pgdata", "/var/lib/postgresql/data")),
        "blog-web-1" => Some(("blog_uploads", "/app/uploads")),
        "search" => Some(("search-data", "/meili_data")),
        _ => None,
    }
}

/// Storyboard app-08's shelf: the images (two used by nothing, one built for another architecture), the volumes,
/// what the engine holds on disk, and what a clean-up would take (a dry run).
fn shelf() -> EngineState {
    let image = |n: u8, name: &str, arch: &str, own_mb: u64, shared_mb: u64, pulled_min: u64| {
        json!({"digest": digest(n), "references": [name], "platform": {"os": "linux", "architecture": arch},
               "unique_bytes": own_mb * MB, "shared_bytes": shared_mb * MB, "pulled_ms": NOW - pulled_min * MIN})
    };
    let day = 1440;
    let images = json!([
        image(1, "node:22-alpine", "arm64", 61, 96, 2 * day),
        image(7, "blog-api", "arm64", 212, 96, 2 * day),
        image(2, "postgres:17", "arm64", 438, 0, 2 * day),
        image(3, "getmeili/meilisearch:v1.11", "arm64", 148, 0, 5 * day),
        image(4, "nginx", "arm64", 192, 0, 41),
        image(5, "legacy/billing:4", "amd64", 1229, 0, 9 * day),
        image(6, "postgres:16", "arm64", 438, 0, 23 * day),
    ]);
    let volume = |name: &str, mb: u64, used: &[&str]| json!({"name": name, "bytes": mb * MB, "used_by": used, "anonymous": false, "labels": {}});
    let volumes = json!([
        volume("blog_pgdata", 2048, &["blog-db-1"]),
        volume("blog_uploads", 180, &["blog-web-1"]),
        volume("search-data", 410, &["search"]),
        volume("scratch", 12, &[]),
    ]);
    let images_mb = 61 + 212 + 96 + 438 + 148 + 192 + 1229 + 438;
    let unused = [(5, 1229), (6, 438)];
    EngineState {
        // The Doze app holds the front door, as it does while it runs.
        fronted: true,
        images: read(images).unwrap_or_default(),
        volumes: read(volumes).unwrap_or_default(),
        disk: read(json!({
            "images_bytes": images_mb * MB, "containers_bytes": 310 * MB, "volumes_bytes": 2650 * MB,
            "build_cache_bytes": 1200 * MB, "logs_bytes": 40 * MB, "reclaimable_bytes": 1667 * MB,
        })),
        meters: read(json!([
            {"id": format!("{:0<64}", "happykare"), "memory_bytes": 9 * MB, "cpu_usec": 0, "cpu_percent": 0.4, "pids": 3,
                "net_rx_bytes": 5440, "net_tx_bytes": 9286},
            {"id": format!("{:0<64}", "blogweb1"), "memory_bytes": 118 * MB, "cpu_usec": 0, "cpu_percent": 3.2, "pids": 12},
        ]))
        .unwrap_or_default(),
        dry_run: read(json!({
            "dry_run": true, "bytes": 1667 * MB,
            "images": unused.map(|(n, mb)| json!({"digest": digest(n), "bytes": mb * MB})),
        })),
        ..EngineState::default()
    }
}

/// The last lines a container of the boards wrote (its kept log), for its page's "What it said" and Logs tab, as the
/// engine sends them: each with its time in UTC in front (board app-07 reads them at +05:30: 14:15:02).
#[must_use]
pub fn log(name: &str) -> Vec<String> {
    let lines: &[&str] = match name {
        "blog-api-1" => return long_log::lines(),
        "blog-db-1" => &[
            "2026-10-11T08:45:02.118000000Z database system is ready to accept connections",
            "2026-10-11T09:40:44.502000000Z checkpoint complete",
            "2026-10-11T09:45:44.007000000Z received fast shutdown request",
        ],
        "happy_kare" => &[
            "2026-10-11T14:03:10.000000000Z /docker-entrypoint.sh: Configuration complete; ready for start up",
            "2026-10-11T14:03:12.000000000Z 172.17.0.1 - - [11/Oct/2026:14:03:12 +0000] \"GET / HTTP/1.1\" 200 615",
        ],
        _ => &["2026-10-11T14:03:12.000000000Z listening on :3000"],
    };
    lines.iter().map(|l| (*l).to_owned()).collect()
}

/// Storyboard app-09's Docker card: a docker CLI from Homebrew, not pointed here, the default socket free.
#[cfg(unix)]
#[must_use]
pub fn docker() -> super::tools::DockerCard {
    use doze_containers_view::default::Decision;
    super::tools::docker_card(&docker_facts(), Decision::Take { leftover: None }, false)
}

/// The facts behind the board's Docker card.
#[must_use]
pub fn docker_facts() -> doze_containers_view::docker::Docker {
    use doze_containers_view::docker::{ContextState, DefaultSocket, Docker, Holder};
    Docker {
        host: "unix:///Users/you/.doze/containers/run/docker.sock".into(),
        context: ContextState::Absent,
        default_socket: DefaultSocket {
            path: "/var/run/docker.sock".into(),
            holder: Holder::None,
            target: None,
            live: false,
        },
        cli: Some("/opt/homebrew/bin/docker".into()),
        cli_version: Some("29.1".into()),
        install_cli: None,
        env_host: None,
        current_context: None,
    }
}
