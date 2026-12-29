#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
//! The words of the live view's other screens. The screens whole are held by
//! doze-containers-tui's snapshots; these hold the rules behind them.
use super::disk_view::{bars, cleaned, legend, preview};
use super::shelf_view::{View, counted, go_to, remove_volume, volume_in_use};
use doze_containers_proto::control::{DiskReclaimView, DiskView};
use doze_display::Tone;
use serde_json::json;

fn would(images: u64, volumes: u64) -> DiskReclaimView {
    let digest = format!("sha256:{}", "ab".repeat(32));
    let images: Vec<_> = (0..images)
        .map(|n| json!({"digest": digest, "references": [format!("img:{n}")], "bytes": 100u64 << 20}))
        .collect();
    let volumes: Vec<_> = (0..volumes)
        .map(|n| json!({"name": format!("vol{n}"), "bytes": 50u64 << 20}))
        .collect();
    serde_json::from_value(
        json!({"dry_run": true, "bytes": 0, "images": images, "volumes": volumes}),
    )
    .unwrap()
}

/// Board tui-08's first line: `:` takes the start of a view's name, and shows which it names.
#[test]
fn the_colon_line_names_a_view_by_how_it_begins() {
    assert_eq!(View::typed("im"), Some(View::Images));
    assert_eq!(View::typed(" D "), Some(View::Disk));
    assert_eq!(View::typed("e"), Some(View::Engine));
    assert_eq!((View::typed(""), View::typed("x")), (None, None));
    let line = go_to("vol");
    assert_eq!(
        line.plain(),
        " :vol▏    containers · images · volumes · disk · engine · settings"
    );
    let bright: Vec<&str> = line
        .0
        .iter()
        .filter(|s| s.tone == Tone::Bright)
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(bright, [":", "▏", "volumes"]);
}

#[test]
fn a_summary_gets_its_noun_and_a_question_its_words() {
    assert_eq!(
        counted("14 · 9.8 GB", "image", "images"),
        "14 images · 9.8 GB"
    );
    assert_eq!(
        counted("1 · 12 MB", "volume", "volumes"),
        "1 volume · 12 MB"
    );
    assert_eq!(
        remove_volume("old", "ol", true).plain(),
        " A volume is data. This cannot be undone. The engine wakes to do it. Type old to remove it: ol▏"
    );
    assert_eq!(
        volume_in_use("data", &["a".into(), "b".into()]),
        "data is mounted by a, b: remove them first"
    );
}

/// Board tui-10: each kind is drawn against the largest; what nothing uses is the bar's light end; a kind that
/// holds something shows at least a cell unless it is under a hundredth of the largest.
#[test]
fn the_bars_are_drawn_against_the_largest_kind() {
    let d = DiskView {
        images_bytes: 3000 << 20,
        volumes_bytes: 1500 << 20,
        containers_bytes: 40 << 20,
        build_cache_bytes: 1 << 20,
        logs_bytes: 0,
        reclaimable_bytes: 0,
    };
    let got: Vec<(usize, usize, String)> = bars(&d, Some(&would(10, 2)), &[])
        .into_iter()
        .map(|b| (b.used, b.unused, b.note))
        .collect();
    assert_eq!(
        got,
        [
            (20, 10, "1000 MB unused".to_owned()),
            (14, 1, "100 MB unused".to_owned()),
            (1, 0, String::new()),
            (0, 0, String::new()),
            (0, 0, String::new()),
        ]
    );
    // Without a dry run nothing is called unused.
    assert!(
        bars(&d, None, &[])
            .iter()
            .all(|b| b.unused == 0 && b.note.is_empty())
    );
    assert!(
        bars(&DiskView::default(), None, &[])
            .iter()
            .all(|b| b.used == 0)
    );
}

/// A volume that was not measured is not one that holds nothing: the bar and the preview say so.
#[test]
fn volumes_that_were_not_measured_are_not_nothing() {
    let volume = |bytes: u64| -> doze_containers_proto::control::VolumeView {
        serde_json::from_value(
            serde_json::json!({"name": "a", "bytes": bytes, "used_by": [], "anonymous": false}),
        )
        .unwrap()
    };
    let of = |held: u64, volumes: &[_]| {
        let d = DiskView {
            volumes_bytes: held,
            ..DiskView::default()
        };
        let b = bars(&d, None, volumes).remove(1);
        (b.size, b.note)
    };
    assert_eq!(of(0, &[volume(0)]), ("-".into(), "1 not measured".into()));
    assert_eq!(of(0, &[]), ("0 B".into(), String::new()));
    let both = [volume(0), volume(48 << 20)];
    assert_eq!(
        of(48 << 20, &both),
        ("48 MB".into(), "1 not measured".into())
    );
    let mut r = would(0, 2);
    r.volumes[1].bytes = 0;
    let said: Vec<String> = preview(&r, true, 120).iter().map(|l| l.plain()).collect();
    assert!(
        said[0].contains("2 volumes, 50 MB and 1 not measured"),
        "{said:?}"
    );
    assert!(said[1].contains("(size not known)"), "{said:?}");
}

/// Board tui-10: the preview is what the key would do, and the key is there only when it would do something.
#[test]
fn the_preview_stands_before_the_key_that_cleans() {
    let said = |r: &DiskReclaimView, volumes| -> Vec<String> {
        preview(r, volumes, 120).iter().map(|l| l.plain()).collect()
    };
    assert_eq!(
        said(&would(5, 1), false),
        [
            " Clean would remove 5 images, 500 MB. Volumes are kept.",
            "   img:0 100 MB · img:1 100 MB · img:2 100 MB · 2 more"
        ]
    );
    assert_eq!(
        said(&would(0, 1), true),
        [
            " Clean would remove 1 volume, 50 MB. A volume is data. This cannot be undone.",
            "   vol0 50 MB"
        ]
    );
    assert_eq!(
        said(&would(0, 1), false),
        [" Clean would remove nothing: no image is unused. Volumes are kept."]
    );
    // Long names were cut at the screen's edge. As many as fit are named, the rest counted.
    let mut long = would(3, 0);
    for i in &mut long.images {
        i.references = i
            .references
            .iter()
            .map(|r| format!("docker.io/library/{r}-alpine-with-a-long-tag"))
            .collect();
    }
    let narrow: Vec<String> = preview(&long, false, 80)
        .iter()
        .map(|l| l.plain())
        .collect();
    assert_eq!(
        narrow[1],
        "   docker.io/library/img:0-alpine-with-a-long-tag 100 MB · 2 more"
    );
    assert!(narrow.iter().all(|l| l.chars().count() <= 80));
    let keys = |r: Option<&DiskReclaimView>, volumes| -> Vec<&'static str> {
        legend(r, volumes).iter().map(|k| k.key).collect()
    };
    assert_eq!(keys(Some(&would(1, 0)), false), ["c", "v", ":", "esc"]);
    assert_eq!(keys(Some(&would(0, 1)), false), ["v", ":", "esc"]);
    assert_eq!(keys(Some(&would(0, 1)), true), ["c", "v", ":", "esc"]);
    assert_eq!(keys(None, true), ["v", ":", "esc"]);
    // A clean-up that found nothing says so, with no before and after.
    let nothing = cleaned(&would(0, 0), Some(1 << 30), Some(&DiskView::default()));
    assert_eq!(nothing.plain(), " ✓  nothing to give back");
}
