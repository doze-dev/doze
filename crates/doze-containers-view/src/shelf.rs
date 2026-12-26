//! The Containers tab's Images and Volumes (storyboard app-08): each image with what it was built for, what only
//! it holds, what it shares, when it was pulled and which containers use it; each volume with its size and who
//! mounts it; and the line over each table.

use crate::Container;
use crate::container::GroupKind;
use crate::format::{ago, bytes, count};
use crate::stock::{ImageRow, VolumeRow};
use doze_containers_proto::control::{DiskReclaimView, DiskView, ImageView, VolumeView};
use doze_order::Order;

/// The titles over the images, in [`ImageLine`]'s order.
pub const IMAGE_HEADER: [&str; 6] = ["Image", "Built for", "Own", "Shared", "Pulled", "Used by"];
/// The titles over the volumes, in [`VolumeLine`]'s order.
pub const VOLUME_HEADER: [&str; 3] = ["Volume", "Size", "Used by"];
/// What is said under "Used by" when nothing does.
pub const NOTHING: &str = "nothing";

/// One image of the Images table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageLine {
    /// Its first name, or its digest cut short.
    pub name: String,
    /// What a removal names: its first name whole, or its digest when nothing names it.
    pub id: String,
    /// `arm64`, or `amd64 · runs translated` for an image built for another architecture than this machine's.
    pub built_for: String,
    /// Whether it runs translated: slower, and worth knowing before blaming the engine.
    pub translated: bool,
    /// What only it holds (`438 MB`).
    pub own: String,
    /// What it shares with other images (`96 MB`), `0` when nothing.
    pub shared: String,
    /// `2 days ago`; `loaded 2 days ago` for an image that was not pulled.
    pub pulled: String,
    /// The containers made from it, a stack's with its stack (`search · market`). Empty: nothing uses it.
    pub used_by: Vec<String>,
}

/// The containers that use image `i`, by name, as the engine said them (`used_by`, its ids): the rule a clean-up
/// keeps by, so the table and the clean-up card never disagree. A stack's with its stack (`search · market`); one
/// not in `containers` (the engine's own builder) by its id cut short. Nothing from an engine that does not say.
fn users(i: &ImageView, containers: &[Container]) -> Vec<String> {
    let mut out: Vec<String> = i
        .used_by
        .iter()
        .flatten()
        .map(|id| match containers.iter().find(|c| c.id == *id) {
            Some(c) => match GroupKind::of(c) {
                GroupKind::Stack(stack) => format!("{} · {stack}", c.name),
                GroupKind::Compose(_) | GroupKind::OnTheirOwn => c.name.clone(),
            },
            None => id.chars().take(12).collect(),
        })
        .collect();
    out.order();
    out
}

/// Whether an image built for `arch` runs translated on a machine of `host_arch` (Go's names: `arm64`, `amd64`).
#[must_use]
pub fn translated(arch: &str, host_arch: &str) -> bool {
    !arch.is_empty() && arch != "unknown" && arch != host_arch
}

impl ImageLine {
    /// The line of `i`, as of `now_ms`, on a machine of `host_arch`.
    #[must_use]
    pub fn of(i: &ImageView, containers: &[Container], host_arch: &str, now_ms: u64) -> Self {
        let row = ImageRow::of(i, now_ms);
        let translated = translated(&i.platform.arch, host_arch);
        ImageLine {
            name: row.name,
            id: i
                .references
                .first()
                .cloned()
                .unwrap_or_else(|| i.digest.to_string()),
            built_for: if translated {
                format!("{} · runs translated", i.platform.arch)
            } else {
                i.platform.arch.clone()
            },
            translated,
            own: row.size,
            shared: row.shared.unwrap_or_else(|| "0".to_owned()),
            pulled: crate::stock::came(i, ago(now_ms.saturating_sub(i.pulled_ms))),
            used_by: users(i, containers),
        }
    }
}

/// The Images table: the images in use first, each lot by name.
#[must_use]
pub fn images(
    items: &[ImageView],
    containers: &[Container],
    host_arch: &str,
    now_ms: u64,
) -> Vec<ImageLine> {
    let mut out: Vec<ImageLine> = items
        .iter()
        .map(|i| ImageLine::of(i, containers, host_arch, now_ms))
        .collect();
    out.order_by(|a, b| {
        a.used_by
            .is_empty()
            .cmp(&b.used_by.is_empty())
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// `14 · 9.8 GB · 5.1 GB used by nothing`: how many, what they hold (the engine's own total when `disk` is
/// known), and what a clean-up would give back (its dry run's figure, when that was asked).
#[must_use]
pub fn images_summary(
    items: &[ImageView],
    disk: Option<&DiskView>,
    dry_run: Option<&DiskReclaimView>,
) -> String {
    let held = disk.map_or_else(
        || items.iter().map(|i| i.unique_bytes).sum(),
        |d| d.images_bytes,
    );
    let mut s = format!("{} · {}", items.len(), bytes(held));
    let unused: u64 = dry_run.map_or(0, |r| r.images.iter().map(|i| i.bytes).sum());
    if unused > 0 {
        s.push_str(&format!(" · {} used by nothing", bytes(unused)));
    }
    s
}

/// The card under the table: `would remove 6 images used by nothing, 5.1 GB. Every volume is kept.`, and the
/// word on its button (`Remove 6 images`). Nothing when a clean-up would take nothing.
#[must_use]
pub fn clean_up(dry_run: &DiskReclaimView) -> Option<(String, String)> {
    let n = dry_run.images.len();
    if n == 0 {
        return None;
    }
    let images = count(n, "image", "images");
    let held: u64 = dry_run.images.iter().map(|i| i.bytes).sum();
    Some((
        format!(
            "would remove {images} used by nothing, {}. Every volume is kept.",
            bytes(held)
        ),
        format!("Remove {images}"),
    ))
}

/// The clean-up card's button while the engine removes what it priced.
pub const CLEANING: &str = "Removing…";

/// What a clean-up did, once the engine answered: `Removed 2 images, 338 MB`, or that there was nothing to take.
#[must_use]
pub fn cleaned(went: &DiskReclaimView) -> String {
    let mut what = Vec::new();
    if !went.images.is_empty() {
        what.push(count(went.images.len(), "image", "images"));
    }
    if !went.volumes.is_empty() {
        what.push(count(went.volumes.len(), "volume", "volumes"));
    }
    if what.is_empty() {
        return "Nothing to remove: every image is in use".to_owned();
    }
    format!("Removed {}, {}", what.join(" and "), bytes(went.bytes))
}

/// What a clean-up the engine refused says: nothing went (images go as one change), and the engine's reason.
#[must_use]
pub fn clean_failed(why: &str) -> String {
    format!("Nothing was removed: {why}")
}

/// One volume of the Volumes table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeLine {
    /// Its name; an unnamed one's is cut short.
    pub name: String,
    /// Its whole name: what a removal names.
    pub full: String,
    /// What it holds.
    pub size: String,
    /// The containers that mount it, by name. Empty: nothing does.
    pub used_by: Vec<String>,
}

/// The containers a volume's `used_by` names, by their names: the engine says them by id. One not in
/// `containers` is said by its id cut short, as a container with no name is.
#[must_use]
pub fn mounted_by(used_by: &[String], containers: &[Container]) -> Vec<String> {
    used_by
        .iter()
        .map(|id| {
            containers
                .iter()
                .find(|c| c.id == *id || c.name == *id)
                .map_or_else(|| id.chars().take(12).collect(), |c| c.name.clone())
        })
        .collect()
}

/// The Volumes table, by name, each with the containers that mount it by name. Removing one asks for its name,
/// typed: a volume is data.
#[must_use]
pub fn volumes(items: &[VolumeView], containers: &[Container]) -> Vec<VolumeLine> {
    let mut out: Vec<VolumeLine> = items
        .iter()
        .map(|v| {
            let row = VolumeRow::of(v);
            VolumeLine {
                name: row.name,
                full: v.name.clone(),
                size: row.size,
                used_by: mounted_by(&v.used_by, containers),
            }
        })
        .collect();
    out.order_by(|a, b| a.name.cmp(&b.name));
    out
}

/// `4 · 2.6 GB`.
#[must_use]
pub fn volumes_summary(items: &[VolumeView]) -> String {
    format!(
        "{} · {}",
        items.len(),
        bytes(items.iter().map(|v| v.bytes).sum())
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;
    use crate::container::tests::container;
    use doze_containers_proto::control::ContainerPhase;
    use serde_json::json;

    const NOW: u64 = 1_796_374_800_000;
    const DAY: u64 = 86_400_000;

    fn image(n: u8, name: &str, arch: &str, own: u64, shared: u64, days: u64) -> ImageView {
        serde_json::from_value(json!({
            "digest": format!("sha256:{}", format!("{n:02x}").repeat(32)),
            "references": [name],
            "platform": {"os": "linux", "architecture": arch},
            "unique_bytes": own, "shared_bytes": shared, "pulled_ms": NOW - days * DAY,
        }))
        .unwrap()
    }

    fn stock() -> (Vec<ImageView>, Vec<Container>) {
        let mut node = image(1, "node:22-alpine", "arm64", 61 << 20, 96 << 20, 2);
        let mut meili = image(2, "getmeili/meilisearch:v1.11", "arm64", 148 << 20, 0, 5);
        let mut billing = image(3, "legacy/billing:4", "amd64", 1200 << 20, 0, 9);
        billing.used_by = Some(Vec::new());
        let mut web = container("blog-web-1", ContainerPhase::Running);
        web.image_digest = node.digest.clone();
        let mut search = container("search", ContainerPhase::Running);
        search.image_digest = meili.digest.clone();
        crate::container::tests::stack(&mut search, "market");
        // What uses each, as the engine says it.
        node.used_by = Some(vec![web.id.clone()]);
        meili.used_by = Some(vec![search.id.clone()]);
        (vec![billing, node, meili], vec![web, search])
    }

    /// Storyboard app-08.
    #[test]
    fn an_image_says_what_it_was_built_for_and_who_uses_it() {
        let (all, users) = stock();
        let got = images(&all, &users, "arm64", NOW);
        let said: Vec<(&str, &str, &str, &str, &str, String)> = got
            .iter()
            .map(|l| {
                (
                    l.name.as_str(),
                    l.built_for.as_str(),
                    l.own.as_str(),
                    l.shared.as_str(),
                    l.pulled.as_str(),
                    l.used_by.join(", "),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (
                    "getmeili/meilisearch:v1.11",
                    "arm64",
                    "148 MB",
                    "0",
                    "5 days ago",
                    "search · market".to_owned()
                ),
                (
                    "node:22-alpine",
                    "arm64",
                    "61 MB",
                    "96 MB",
                    "2 days ago",
                    "blog-web-1".to_owned()
                ),
                (
                    "legacy/billing:4",
                    "amd64 · runs translated",
                    "1.2 GB",
                    "0",
                    "9 days ago",
                    String::new()
                ),
            ]
        );
        assert!(got[2].translated && !got[0].translated);
        // What a removal names: the name whole, or the digest of an image nothing names.
        assert_eq!(got[2].id, "legacy/billing:4");
        let mut unnamed = all[0].clone();
        unnamed.references.clear();
        assert_eq!(
            ImageLine::of(&unnamed, &users, "arm64", NOW).id,
            unnamed.digest.to_string()
        );
        assert!(!translated("amd64", "amd64") && !translated("unknown", "arm64"));
    }

    #[test]
    fn the_summary_and_the_clean_up_card_take_the_dry_runs_figures() {
        let (all, _) = stock();
        let billing = &all[0];
        let dry: DiskReclaimView = serde_json::from_value(json!({
            "dry_run": true, "bytes": 1200u64 << 20,
            "images": [{"digest": billing.digest, "references": ["legacy/billing:4"], "bytes": 1200u64 << 20}],
        }))
        .unwrap();
        let disk = DiskView {
            images_bytes: 10_523_000_000,
            ..DiskView::default()
        };
        assert_eq!(
            images_summary(&all, Some(&disk), Some(&dry)),
            "3 · 9.8 GB · 1.2 GB used by nothing"
        );
        assert_eq!(images_summary(&all, None, None), "3 · 1.4 GB");
        assert_eq!(
            clean_up(&dry),
            Some((
                "would remove 1 image used by nothing, 1.2 GB. Every volume is kept.".to_owned(),
                "Remove 1 image".to_owned()
            ))
        );
        assert_eq!(clean_up(&DiskReclaimView::default()), None);
        let went = DiskReclaimView {
            dry_run: false,
            ..dry
        };
        assert_eq!(cleaned(&went), "Removed 1 image, 1.2 GB");
        assert_eq!(
            cleaned(&DiskReclaimView::default()),
            "Nothing to remove: every image is in use"
        );
        assert_eq!(
            clean_failed("the blob store is read-only"),
            "Nothing was removed: the blob store is read-only"
        );
    }

    #[test]
    fn a_volume_says_its_size_and_who_mounts_it() {
        let v = |name: &str, bytes: u64, used: &[&str]| VolumeView {
            name: name.into(),
            bytes,
            used_by: used.iter().map(|s| (*s).to_owned()).collect(),
            anonymous: false,
            labels: std::collections::BTreeMap::new(),
        };
        let all = [
            v("uploads", 600 << 20, &[]),
            v("blog_pgdata", 2 << 30, &["blog-db-1"]),
        ];
        let got = volumes(&all, &[]);
        assert_eq!(
            (
                got[0].name.as_str(),
                got[0].size.as_str(),
                got[0].used_by.len()
            ),
            ("blog_pgdata", "2.0 GB", 1)
        );
        assert!(got[1].used_by.is_empty());
        // An unnamed volume is shown cut short, and removed by its whole name.
        let mut unnamed = v("0123456789abcdef0123456789abcdef", 1, &[]);
        unnamed.anonymous = true;
        let line = &volumes(&[unnamed], &[])[0];
        assert_eq!(
            (line.name.as_str(), line.full.as_str()),
            ("0123456789ab (unnamed)", "0123456789abcdef0123456789abcdef")
        );
        assert_eq!(volumes_summary(&all), "2 · 2.6 GB");
    }
}
