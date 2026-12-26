//! Storyboard app-08's shelf, split from fixtures.rs for its size.

use super::*;
use doze_containers_view::Here;

/// Storyboard app-08's shelf: the images (two used by nothing, one built for another architecture), the volumes,
/// what the engine holds on disk, and what a clean-up would take (a dry run).
pub(super) fn shelf() -> EngineState {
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
        here: Here::Fronted,
        known: EngineModel {
            images: read(images).unwrap_or_default(),
            volumes: read(volumes).unwrap_or_default(),
            disk: read(json!({
                "images_bytes": images_mb * MB, "containers_bytes": 310 * MB, "volumes_bytes": 2650 * MB,
                "build_cache_bytes": 1200 * MB, "logs_bytes": 40 * MB, "reclaimable_bytes": 1667 * MB,
            })),
            reclaimable: read(json!({
                "dry_run": true, "bytes": 1667 * MB,
                "images": unused.map(|(n, mb)| json!({"digest": digest(n), "bytes": mb * MB})),
            })),
            ..EngineModel::default()
        },
        meters: read(json!([
            {"id": format!("{:0<64}", "happykare"), "memory_bytes": 9 * MB, "cpu_usec": 0, "cpu_percent": 0.4, "pids": 3,
                "net_rx_bytes": 5440, "net_tx_bytes": 9286},
            {"id": format!("{:0<64}", "blogweb1"), "memory_bytes": 118 * MB, "cpu_usec": 0, "cpu_percent": 3.2, "pids": 12},
        ]))
        .unwrap_or_default(),
        ..EngineState::default()
    }
}
