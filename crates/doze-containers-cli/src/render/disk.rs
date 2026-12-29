//! The `Disk` kind (`disk`) and the `Reclaim` kind (`clean`).

use crate::out::{Render, doc, object};
use crate::paint::Paint;
use doze_containers_client::control::{DiskReclaimView, DiskView};
use doze_containers_view::disk::{self, Counts, Plan};
use doze_containers_view::left_volumes::Origins;
use serde_json::{Value, json};

/// What the engine holds on disk.
pub(crate) struct Disk {
    pub view: DiskView,
    pub counts: Counts,
}

impl Render for Disk {
    fn human(&self, p: Paint) -> String {
        p.block(&disk::lines(&self.view, &self.counts))
    }

    fn doc(&self) -> Value {
        let d = &self.view;
        doc(
            "Disk",
            object(json!({
                "imagesBytes": d.images_bytes,
                "containersBytes": d.containers_bytes,
                "volumesBytes": d.volumes_bytes,
                "buildCacheBytes": d.build_cache_bytes,
                "logsBytes": d.logs_bytes,
                "totalBytes": disk::total(d),
                "reclaimableBytes": d.reclaimable_bytes,
                "imageCount": self.counts.images,
                "volumeCount": self.counts.volumes,
                "unusedImagesBytes": self.counts.unused_image_bytes,
                "unusedVolumeCount": self.counts.unused_volumes,
            })),
        )
    }
}

/// What `clean` gave back, or with `--dry-run` would.
pub(crate) struct Reclaim {
    /// The engine's answer: what went, or its dry run when nothing was asked to go or nothing would.
    pub view: DiskReclaimView,
    /// `--dry-run` was given: the preview is the result.
    pub preview: bool,
    /// `--volumes` was given.
    pub volumes: bool,
    /// Without `--volumes`: the volumes no container mounts, when counted.
    pub unused_volumes: Option<usize>,
    pub now_ms: u64,
    /// Whose the unnamed volumes were, as far as it is known.
    pub origins: Origins,
}

impl Reclaim {
    pub(crate) fn plan(&self) -> Plan<'_> {
        Plan {
            r: &self.view,
            volumes: self.volumes,
            unused_volumes: self.unused_volumes,
            now_ms: self.now_ms,
            origins: &self.origins,
        }
    }
}

impl Render for Reclaim {
    fn human(&self, p: Paint) -> String {
        if self.preview {
            p.block(&self.plan().preview())
        } else if self.view.dry_run {
            // Nothing would go, so nothing was asked of the engine: said as a clean with nothing to give back.
            p.block(&[disk::removed(&DiskReclaimView::default())])
        } else {
            p.block(&[disk::removed(&self.view)])
        }
    }

    fn doc(&self) -> Value {
        let r = &self.view;
        let images: Vec<Value> = r
            .images
            .iter()
            .map(|i| json!({"digest": i.digest.to_string(), "references": i.references, "bytes": i.bytes}))
            .collect();
        let volumes: Vec<Value> = r
            .volumes
            .iter()
            .map(|v| {
                let from = self.origins.get(&v.name);
                object(json!({
                    "name": v.name,
                    "bytes": v.bytes,
                    "container": from.map(|o| &o.container),
                    "image": from.map(|o| &o.image),
                }))
            })
            .collect();
        doc(
            "Reclaim",
            json!({"dryRun": r.dry_run, "bytes": r.bytes, "images": images, "volumes": volumes}),
        )
    }
}
