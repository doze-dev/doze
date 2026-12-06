//! "Worth doing" (storyboard app-12): what nothing is broken about and a person may still want to do. The app
//! derives these from what the engine lists; the engine reports only what is broken ([`crate::needs`]).

use crate::format::{ago, bytes, count};
use crate::invocation::Os;
use crate::shelf;
use doze_containers_proto::control::{DiskReclaimView, ImageView};

/// Unused images are worth a line once a clean-up would give back this much.
pub const UNUSED_WORTH_BYTES: u64 = 1 << 30;

/// What a person can do about an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// Open the Images table.
    SeeTheList,
    /// The clean-up, after its preview.
    CleanUp,
    /// Put the item away.
    Dismiss,
}

impl Do {
    /// The word on its button.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Do::SeeTheList => "See the list",
            Do::CleanUp => "Clean up",
            Do::Dismiss => "Dismiss",
        }
    }
}

/// One item worth doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What it is, for a surface that remembers a dismissal: `unused-images`, `translated:<image>`.
    pub id: String,
    /// `5.1 GB of images nothing uses`.
    pub title: String,
    /// `6 images, the oldest pulled 23 days ago`.
    pub detail: String,
    /// What a person can do.
    pub actions: Vec<Do>,
}

fn unused(dry_run: &DiskReclaimView, images: &[ImageView], now_ms: u64) -> Option<Item> {
    let held: u64 = dry_run.images.iter().map(|i| i.bytes).sum();
    if held < UNUSED_WORTH_BYTES {
        return None;
    }
    let oldest = dry_run
        .images
        .iter()
        .filter_map(|gone| images.iter().find(|i| i.digest == gone.digest))
        .map(|i| i.pulled_ms)
        .min();
    let n = count(dry_run.images.len(), "image", "images");
    Some(Item {
        id: "unused-images".to_owned(),
        title: format!("{} of images nothing uses", bytes(held)),
        detail: match oldest {
            Some(t) => format!("{n}, the oldest pulled {}", ago(now_ms.saturating_sub(t))),
            None => n,
        },
        actions: vec![Do::SeeTheList, Do::CleanUp],
    })
}

fn translated(i: &ImageView, host_arch: &str, os: Os) -> Option<Item> {
    if !shelf::translated(&i.platform.arch, host_arch) {
        return None;
    }
    let name = i.references.first()?;
    let on = match (os, host_arch) {
        (Os::Mac, "arm64") => "Apple silicon".to_owned(),
        _ => format!("an {host_arch} machine"),
    };
    Some(Item {
        id: format!("translated:{name}"),
        title: format!("{name} runs translated"),
        detail: format!(
            "{} {} image on {on}: it works, slower",
            if i.platform.arch.starts_with('a') {
                "an"
            } else {
                "a"
            },
            i.platform.arch
        ),
        actions: vec![Do::Dismiss],
    })
}

/// The items worth doing: the unused images when a clean-up's dry run was asked and it would give back enough,
/// then each named image that runs translated on this machine (`host_arch` in Go's names).
#[must_use]
pub fn items(
    images: &[ImageView],
    dry_run: Option<&DiskReclaimView>,
    host_arch: &str,
    os: Os,
    now_ms: u64,
) -> Vec<Item> {
    let mut out: Vec<Item> = dry_run
        .and_then(|r| unused(r, images, now_ms))
        .into_iter()
        .collect();
    out.extend(images.iter().filter_map(|i| translated(i, host_arch, os)));
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_796_374_800_000;
    const DAY: u64 = 86_400_000;

    fn image(n: u8, name: &str, arch: &str, days: u64) -> ImageView {
        serde_json::from_value(json!({
            "digest": format!("sha256:{}", format!("{n:02x}").repeat(32)),
            "references": [name],
            "platform": {"os": "linux", "architecture": arch},
            "unique_bytes": 1u64 << 30, "shared_bytes": 0, "pulled_ms": NOW - days * DAY,
        }))
        .unwrap()
    }

    /// Storyboard app-12, "Worth doing".
    #[test]
    fn unused_images_and_a_translated_image_are_worth_a_line_each() {
        let images = [
            image(1, "postgres:16", "arm64", 23),
            image(2, "legacy/billing:4", "amd64", 9),
        ];
        let gone: Vec<_> = images
            .iter()
            .map(|i| json!({"digest": i.digest, "bytes": 2_738_000_000u64}))
            .collect();
        let dry: DiskReclaimView =
            serde_json::from_value(json!({"dry_run": true, "images": gone, "bytes": 1})).unwrap();
        let got = items(&images, Some(&dry), "arm64", Os::Mac, NOW);
        let said: Vec<(&str, &str, Vec<&str>)> = got
            .iter()
            .map(|i| {
                (
                    i.title.as_str(),
                    i.detail.as_str(),
                    i.actions.iter().map(|a| a.label()).collect(),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (
                    "5.1 GB of images nothing uses",
                    "2 images, the oldest pulled 23 days ago",
                    vec!["See the list", "Clean up"]
                ),
                (
                    "legacy/billing:4 runs translated",
                    "an amd64 image on Apple silicon: it works, slower",
                    vec!["Dismiss"]
                ),
            ]
        );
        assert_eq!(got[1].id, "translated:legacy/billing:4");
    }

    #[test]
    fn a_little_to_give_back_is_not_worth_a_line_and_nothing_is_said_without_a_dry_run() {
        let images = [image(1, "nginx", "arm64", 1)];
        let small: DiskReclaimView = serde_json::from_value(json!({
            "dry_run": true, "bytes": 1,
            "images": [{"digest": images[0].digest, "bytes": UNUSED_WORTH_BYTES - 1}],
        }))
        .unwrap();
        assert!(items(&images, Some(&small), "arm64", Os::Mac, NOW).is_empty());
        assert!(items(&images, None, "arm64", Os::Mac, NOW).is_empty());
        let on_linux = items(&images, None, "amd64", Os::Linux, NOW);
        assert_eq!(
            on_linux[0].detail,
            "an arm64 image on an amd64 machine: it works, slower"
        );
    }
}
