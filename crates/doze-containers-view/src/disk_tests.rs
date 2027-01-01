#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use doze_containers_proto::control::VolumeGone;

const NOW: u64 = 1_796_374_800_000;
const MB: u64 = 1 << 20;

fn plain(lines: &[Line]) -> Vec<String> {
    lines.iter().map(Line::plain).collect()
}

fn image(name: &str, bytes: u64) -> ImageGone {
    ImageGone {
        digest: format!("sha256:{}", "ef".repeat(32)).parse().unwrap(),
        references: if name.is_empty() {
            Vec::new()
        } else {
            vec![name.to_owned()]
        },
        bytes,
    }
}

/// Six images (5.1 GB) and one unused volume (0.6 GB): the boards' clean-up.
fn reclaim() -> DiskReclaimView {
    let mut images = vec![
        image("node:20-alpine", 412 * MB),
        image("postgres:16", 438 * MB),
    ];
    images.extend((0..4).map(|n| image(&format!("old:{n}"), 1093 * MB)));
    DiskReclaimView {
        dry_run: true,
        images,
        volumes: vec![VolumeGone {
            name: "old_pgdata".into(),
            bytes: 614 * MB,
            last_used_ms: Some(NOW - 23 * 86_400_000),
        }],
        bytes: (412 + 438 + 4 * 1093 + 614) * MB,
    }
}

/// Board cli-11, `disk`.
#[test]
fn disk_says_each_kind_and_what_is_not_used() {
    let d = DiskView {
        images_bytes: 10_522_669_875,
        containers_bytes: 1_288_490_189,
        volumes_bytes: 2_791_728_742,
        build_cache_bytes: 419 * MB,
        logs_bytes: 88 * MB,
        reclaimable_bytes: 6_120_328_397,
    };
    let c = Counts {
        images: Some(14),
        unused_image_bytes: Some(5_476_083_302),
        volumes: Some(4),
        unused_volumes: Some(1),
    };
    assert_eq!(
        plain(&lines(&d, &c)),
        [
            "images       9.8 GB   14 images · 5.1 GB not used by any container",
            "containers   1.2 GB",
            "volumes      2.6 GB   4 volumes · 1 not used by any container",
            "build cache  419 MB",
            "logs         88 MB",
            "total        14 GB in use · 5.7 GB reclaimable",
        ]
    );
    // Nothing unused is not worth a clause.
    let tidy = Counts {
        unused_image_bytes: Some(0),
        unused_volumes: Some(0),
        ..c
    };
    assert_eq!(
        lines(&d, &tidy)[2].plain(),
        "volumes      2.6 GB   4 volumes"
    );
    // An engine asked for nothing but the totals still reads.
    assert_eq!(
        lines(&d, &Counts::default())[0].plain(),
        "images       9.8 GB"
    );
    assert_eq!(
        summary(&DiskView::default()),
        "0 B in use · 0 B reclaimable"
    );
}

/// Board cli-11, `clean --dry-run`: images named, volumes kept, nothing removed.
#[test]
fn the_dry_run_names_what_would_go_and_keeps_volumes() {
    let with_volumes = reclaim();
    let mut r = reclaim();
    r.volumes.clear();
    let plan = Plan {
        r: &r,
        volumes: false,
        unused_volumes: Some(1),
        now_ms: NOW,
        origins: &Origins::new(),
    };
    assert_eq!(
        plain(&plan.preview()),
        [
            "would remove 6 images, 5.1 GB",
            "  old:0            1.1 GB",
            "  old:1            1.1 GB   … 4 more: -o json lists all",
            "would keep every volume (add --volumes to include the 1 unused)",
            "nothing removed",
        ]
    );
    let with = Plan {
        r: &with_volumes,
        volumes: true,
        unused_volumes: None,
        now_ms: NOW,
        origins: &Origins::new(),
    };
    let said = plain(&with.preview());
    assert_eq!(said[3], "would remove 1 volume, 614 MB");
    assert_eq!(said[4], "  old_pgdata   614 MB   last used 23 days ago");
    // Nothing at all.
    let empty = DiskReclaimView::default();
    let none = Plan {
        r: &empty,
        volumes: false,
        unused_volumes: None,
        now_ms: NOW,
        origins: &Origins::new(),
    };
    assert!(none.nothing());
    assert_eq!(
        plain(&none.preview()),
        ["would keep every volume", "nothing to remove"]
    );
}

/// The largest come first, and an image that is all other images' layers is not said to be 0 B without a word.
#[test]
fn an_image_that_gives_nothing_back_says_why() {
    let r = DiskReclaimView {
        images: vec![image("debian:12", 0), image("app:1", 40 * MB)],
        ..DiskReclaimView::default()
    };
    assert_eq!(
        plain(&image_rows(&r)),
        [
            "  app:1       40 MB",
            "  debian:12   0 B   its layers are other images' too",
        ]
    );
}

/// Board cli-12: volumes need their word typed.
#[test]
fn volumes_go_only_on_the_typed_word() {
    let r = reclaim();
    let plan = Plan {
        r: &r,
        volumes: true,
        unused_volumes: None,
        now_ms: NOW,
        origins: &Origins::new(),
    };
    assert!(plan.takes_volumes());
    assert_eq!(
        plain(&plan.warning()),
        [
            "will remove 6 images, 5.1 GB",
            "will remove 1 volume, 614 MB",
            "  old_pgdata   614 MB   last used 23 days ago",
            "A volume is data. This cannot be undone.",
        ]
    );
    assert_eq!(
        plan.typed_question().plain(),
        "Type the word volumes to go on: "
    );
    assert_eq!(VOLUMES_WORD, "volumes");
    let done = DiskReclaimView {
        dry_run: false,
        ..r.clone()
    };
    assert_eq!(
        removed(&done).plain(),
        "✓  removed 6 images and 1 volume · 5.7 GB back"
    );
    let p = plan.needs_a_yes(&Invocation::DZC);
    assert_eq!(
        (p.code.exit, p.message.as_str(), p.fix.as_deref()),
        (
            9,
            "removing 1 volume needs the word volumes typed at a terminal",
            Some("dzc clean --volumes -y --force")
        )
    );
    assert_eq!(
        p.notes,
        [
            "old_pgdata   614 MB   last used 23 days ago",
            "a volume is data, and this cannot be undone"
        ]
    );
}

#[test]
fn images_alone_go_on_a_yes() {
    let mut r = reclaim();
    r.volumes.clear();
    let plan = Plan {
        r: &r,
        volumes: false,
        unused_volumes: None,
        now_ms: NOW,
        origins: &Origins::new(),
    };
    assert_eq!(plan.warning().len(), 3, "the images are named");
    assert_eq!(YES_QUESTION, "Remove them?");
    let p = plan.needs_a_yes(&Invocation::DOZE);
    assert_eq!(
        (p.message.as_str(), p.fix.as_deref()),
        (
            "removing 6 images, 5.1 GB needs a yes",
            Some("doze containers clean -y")
        )
    );
    assert_eq!(image_name(&image("", 1)), "sha256:efefefefefef (untagged)");
    assert_eq!(
        removed(&DiskReclaimView::default()).plain(),
        "✓  nothing to give back"
    );
}

/// A volume that nobody named is told by whose it was; one that is not known is said not to be.
#[test]
fn an_unnamed_volume_says_whose_it_was() {
    let gone = |name: String| VolumeGone {
        name,
        bytes: 39 * MB,
        last_used_ms: None,
    };
    let known = "6bb942bdb3cc".to_owned() + &"0".repeat(52);
    let r = DiskReclaimView {
        volumes: vec![gone(known.clone()), gone("f".repeat(64))],
        ..DiskReclaimView::default()
    };
    let origin = crate::left_volumes::Origin {
        container: "db".into(),
        image: "docker.io/library/postgres:18".into(),
    };
    let origins = Origins::from([(known, origin)]);
    assert_eq!(
        plain(&volume_rows(&r, NOW, &origins)),
        [
            "  6bb942bdb3cc   39 MB   unnamed, of db (postgres:18)",
            "  ffffffffffff   39 MB   unnamed: its container is gone, and which it was is not known",
        ]
    );
}
