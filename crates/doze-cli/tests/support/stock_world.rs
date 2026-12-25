//! The world of tests/containers_stock.rs: what the scripted engine keeps, what it tells of a change, and what a
//! surface shows of it. Split from the test for its size.
#![allow(dead_code, clippy::unwrap_used, clippy::indexing_slicing)]

use doze_containers_client::control::{
    ContainerView, DiskReclaimView, DiskView, EventKind, ImageView, VolumeView,
};
use doze_containers_view::container::GroupKind;
use doze_containers_view::fold::images_only;
use doze_containers_view::shelf;
use serde_json::{Value, json};

pub(crate) const NOW: u64 = 1_796_374_800_000;
pub(crate) const MB: u64 = 1 << 20;

pub(crate) fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

pub(crate) fn image(n: u8, name: &str) -> ImageView {
    serde_json::from_value(json!({
        "digest": digest(n), "references": [name], "platform": {"os": "linux", "architecture": "arm64"},
        "unique_bytes": u64::from(n) * 10 * MB, "shared_bytes": 0, "pulled_ms": NOW - 60_000,
    }))
    .unwrap()
}

/// A container from image `n`, labelled as its maker labels it, with the owner the engine says from those labels.
pub(crate) fn container(name: &str, n: u8, labels: Value) -> ContainerView {
    let mut c: ContainerView = serde_json::from_value(json!({
        "id": format!("{:0<64}", name.replace('-', "")), "name": name, "image": "x",
        "image_digest": digest(n), "phase": "running", "created_ms": NOW - 60_000,
        "request": {"labels": labels, "ports": []}, "sleep": {"rule": "default"},
    }))
    .unwrap();
    c.owner = doze_containers_client::control::Owner::of(&c.request.labels);
    c
}

pub(crate) fn volume(name: &str, used_by: &[&ContainerView], labels: Value) -> VolumeView {
    serde_json::from_value(json!({
        "name": name, "bytes": 7 * MB, "anonymous": false, "labels": labels,
        "used_by": used_by.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
    }))
    .unwrap()
}

/// What the engine keeps: the truth every surface is held to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct World {
    pub(crate) containers: Vec<ContainerView>,
    pub(crate) images: Vec<ImageView>,
    pub(crate) volumes: Vec<VolumeView>,
}

impl World {
    /// Each image's users, as the engine says them: the containers made from it.
    pub(crate) fn settle(&mut self) {
        for i in &mut self.images {
            let users = self
                .containers
                .iter()
                .filter(|c| c.image_digest == i.digest);
            i.used_by = Some(users.map(|c| c.id.clone()).collect());
        }
    }

    /// The engine's dry run with volumes: images no container uses, volumes no container mounts and no stack's.
    pub(crate) fn reclaim(&self) -> DiskReclaimView {
        let images: Vec<Value> = self
            .images
            .iter()
            .filter(|i| i.used_by.as_ref().is_some_and(Vec::is_empty))
            .map(|i| json!({"digest": i.digest, "references": i.references, "bytes": i.unique_bytes}))
            .collect();
        let volumes: Vec<Value> = self
            .volumes
            .iter()
            .filter(|v| v.used_by.is_empty() && !v.labels.contains_key("dev.doze.stack"))
            .map(|v| json!({"name": v.name, "bytes": v.bytes}))
            .collect();
        let bytes: u64 = images
            .iter()
            .chain(&volumes)
            .map(|g| g["bytes"].as_u64().unwrap())
            .sum();
        serde_json::from_value(
            json!({"dry_run": true, "images": images, "volumes": volumes, "bytes": bytes}),
        )
        .unwrap()
    }

    pub(crate) fn disk(&self) -> DiskView {
        DiskView {
            images_bytes: self.images.iter().map(|i| i.unique_bytes).sum(),
            volumes_bytes: self.volumes.iter().map(|v| v.bytes).sum(),
            ..DiskView::default()
        }
    }

    /// What the engine tells of the change from `self` to `next`: each thing that differs, then the disk.
    pub(crate) fn told(&self, next: &World) -> Vec<EventKind> {
        let mut out = Vec::new();
        for c in &next.containers {
            if !self.containers.contains(c) {
                out.push(EventKind::Container(Box::new(c.clone())));
            }
        }
        for c in self
            .containers
            .iter()
            .filter(|c| !next.containers.iter().any(|n| n.id == c.id))
        {
            out.push(EventKind::ContainerRemoved { id: c.id.clone() });
        }
        for i in next.images.iter().filter(|i| !self.images.contains(i)) {
            out.push(EventKind::Image(i.clone()));
        }
        for i in self
            .images
            .iter()
            .filter(|i| !next.images.iter().any(|n| n.digest == i.digest))
        {
            out.push(EventKind::ImageRemoved {
                digest: i.digest.clone(),
            });
        }
        for v in next.volumes.iter().filter(|v| !self.volumes.contains(v)) {
            out.push(EventKind::Volume(v.clone()));
        }
        for v in self
            .volumes
            .iter()
            .filter(|v| !next.volumes.iter().any(|n| n.name == v.name))
        {
            out.push(EventKind::VolumeRemoved {
                name: v.name.clone(),
            });
        }
        if (self.disk(), self.reclaim()) != (next.disk(), next.reclaim()) {
            out.push(EventKind::Disk {
                disk: next.disk(),
                reclaimable: next.reclaim(),
            });
        }
        out
    }

    /// The scripted engine's answers for this world (the newest put before the rest), its events left open.
    pub(crate) fn answers(&self, seq: u64) -> Vec<String> {
        let line = |on: &str, when: Value, frames: Value| {
            json!({"on": on, "when": when, "frames": frames, "repeat": true}).to_string()
        };
        let engine = json!({"vm": "awake", "running": self.containers.len(), "version": "0.1.9", "seq": seq});
        vec![
            line(
                "engine.status",
                json!({}),
                json!([{"ok": {"engine": engine}}]),
            ),
            line(
                "container.list",
                json!({}),
                json!([{"ok": {"containers": self.containers}}]),
            ),
            line(
                "image.list",
                json!({}),
                json!([{"ok": {"images": self.images}}]),
            ),
            line(
                "volume.list",
                json!({}),
                json!([{"ok": {"volumes": self.volumes}}]),
            ),
            line(
                "disk.usage",
                json!({}),
                json!([{"ok": {"disk": self.disk()}}]),
            ),
            line(
                "disk.reclaim",
                json!({"dry_run": true, "volumes": true}),
                json!([{"ok": {"reclaimed": self.reclaim()}}]),
            ),
            line(
                "disk.reclaim",
                json!({"dry_run": true, "volumes": null}),
                json!([{"ok": {"reclaimed": images_only(&self.reclaim())}}]),
            ),
            line(
                "disk.reclaim",
                json!({"dry_run": null, "volumes": null}),
                json!([{"ok": {"reclaimed": DiskReclaimView { dry_run: false, ..images_only(&self.reclaim()) }}}]),
            ),
        ]
    }
}

/// What a surface shows of the stock: each image's row with its users (the table), each volume with who mounts it,
/// each container's owner, and the clean-up card.
#[derive(Debug, PartialEq)]
pub(crate) struct Seen {
    pub(crate) images: Vec<(String, Vec<String>)>,
    pub(crate) volumes: Vec<(String, Vec<String>)>,
    pub(crate) owners: Vec<(String, GroupKind)>,
    pub(crate) clean_up: Option<(String, String)>,
    /// The table's "used by nothing" names the images the card removes: one fact. (Between the events of one
    /// change it may not, for as long as the rest of them take to arrive.)
    pub(crate) one_fact: bool,
}

pub(crate) fn seen(
    containers: &[doze_containers_view::Container],
    images: &[ImageView],
    volumes: &[VolumeView],
    reclaimable: Option<&DiskReclaimView>,
) -> Seen {
    let rows = shelf::images(images, containers, "arm64", NOW);
    let clean = reclaimable.map(images_only);
    // The table's "used by nothing" and the card are the same fact.
    let mut unused: Vec<&str> = rows
        .iter()
        .filter(|r| r.used_by.is_empty())
        .map(|r| r.name.as_str())
        .collect();
    let mut gone: Vec<&str> = clean
        .iter()
        .flat_map(|c| &c.images)
        .map(|g| g.references[0].as_str())
        .collect();
    unused.sort_unstable();
    gone.sort_unstable();
    let one_fact = unused == gone;
    let mut out = Seen {
        images: rows.into_iter().map(|r| (r.name, r.used_by)).collect(),
        volumes: shelf::volumes(volumes, containers)
            .into_iter()
            .map(|v| (v.full, v.used_by))
            .collect(),
        owners: containers
            .iter()
            .map(|c| (c.name.clone(), GroupKind::of(c)))
            .collect(),
        clean_up: clean.as_ref().and_then(shelf::clean_up),
        one_fact,
    };
    out.images.sort();
    out.volumes.sort();
    out.owners.sort();
    out
}
