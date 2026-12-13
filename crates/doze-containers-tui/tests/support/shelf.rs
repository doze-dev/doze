//! Boards tui-07 to tui-11's world: the five containers each made from its image, the images and volumes of
//! boards 8 and 9, and what a clean-up would remove (board 10).

use super::*;
use doze_containers_tui::Msg;
use serde_json::{Value, json};

pub(crate) const DAY: u64 = 24 * 60 * MIN;

pub(crate) fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

pub(crate) fn image(
    n: u8,
    name: &str,
    arch: &str,
    own_mb: u64,
    shared_mb: u64,
    ago_ms: u64,
) -> Value {
    json!({
        "digest": digest(n), "references": [name], "platform": {"os": "linux", "architecture": arch},
        "unique_bytes": own_mb << 20, "shared_bytes": shared_mb << 20, "pulled_ms": NOW - ago_ms,
        // What uses it, by id, as the engine says it: the containers of [`world`] made from it.
        "used_by": world().iter().filter(|c| c.image_digest.to_string() == digest(n)).map(|c| c.id.clone()).collect::<Vec<_>>(),
    })
}

/// Board tui-08's images and tui-09's volumes, with what a clean-up would remove (tui-10).
pub(crate) fn shelf() -> Stock {
    let images = json!([
        image(1, "node:22-alpine", "arm64", 61, 96, 2 * DAY),
        image(2, "postgres:17", "arm64", 438, 0, 2 * DAY),
        image(3, "nginx", "arm64", 192, 0, 41 * MIN),
        image(4, "legacy/billing:4", "amd64", 1229, 0, 9 * DAY),
        image(5, "postgres:16", "arm64", 438, 0, 23 * DAY),
    ]);
    // Who mounts a volume, by id, as the engine says it (audit 2026-12-09: the screens said the ids).
    let volumes = json!([
        {"name": "shop_pgdata", "bytes": 2u64 << 30, "used_by": [id("shop-db-1")], "anonymous": false},
        {"name": "old_pgdata", "bytes": 614u64 << 20, "used_by": [], "anonymous": false},
        {"name": format!("a81f{}", "0".repeat(60)), "bytes": 12u64 << 20, "used_by": [id("happy_kare")], "anonymous": true},
        {"name": "cache", "bytes": 4u64 << 20, "used_by": [id("shop-web-1")], "anonymous": false},
    ]);
    let gone = json!([
        {"digest": digest(4), "references": ["legacy/billing:4"], "bytes": 1229u64 << 20},
        {"digest": digest(5), "references": ["postgres:16"], "bytes": 438u64 << 20},
    ]);
    // The engine's dry run with volumes: the images alone are the clean-up without them (1667 MB).
    let reclaimable = json!({
        "dry_run": true, "images": gone, "bytes": 2281u64 << 20,
        "volumes": [{"name": "old_pgdata", "bytes": 614u64 << 20, "last_used_ms": NOW - 23 * DAY}],
    });
    Stock {
        images: serde_json::from_value(images).unwrap(),
        volumes: serde_json::from_value(volumes).unwrap(),
        disk: disk(),
        reclaimable: serde_json::from_value(reclaimable).unwrap(),
    }
}

/// What the engine keeps beside containers, as a test sets it.
pub(crate) struct Stock {
    pub(crate) images: Vec<doze_containers_client::control::ImageView>,
    pub(crate) volumes: Vec<doze_containers_client::control::VolumeView>,
    pub(crate) disk: DiskView,
    pub(crate) reclaimable: doze_containers_client::control::DiskReclaimView,
}

/// The five containers, each made from its image, the database with its volume.
pub(crate) fn world() -> Vec<doze_containers_client::control::ContainerView> {
    let mut all = containers();
    for (c, n) in all.iter_mut().zip([1u8, 3, 2, 3, 3]) {
        c.image_digest = serde_json::from_value(json!(digest(n))).unwrap();
    }
    all[2].request = serde_json::from_value(json!({
        "labels": {"com.docker.compose.project": "shop", "com.docker.compose.service": "db"},
        "ports": [{"host_ip": null, "host_port": {"Fixed": 5432}, "container_port": 5432, "protocol": "Tcp"}],
        "mounts": [{"Volume": {"name": "shop_pgdata", "target": "/var/lib/postgresql/data", "read_only": false, "nocopy": false, "subpath": null}}],
        "env": ["POSTGRES_PASSWORD=example", "PGDATA=/var/lib/postgresql/data"],
    }))
    .unwrap();
    all[2].owner = doze_containers_client::control::Owner::of(&all[2].request.labels);
    all[2].health = Some("healthy".into());
    all
}

/// A world opened, the shelf read.
pub(crate) fn opened(engine: doze_containers_client::control::EngineView) -> Run {
    let mut run = Run::opened(engine, world());
    run.send(Msg::Stats(stats()));
    run
}
