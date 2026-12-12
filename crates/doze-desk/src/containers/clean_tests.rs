#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use serde_json::json;

/// A clean-up's view: `images` images of 169 MB each, as a dry run (`dry`) or what went.
fn view(images: usize, dry: bool) -> DiskReclaimView {
    let one = 169u64 << 20;
    let list: Vec<_> = (0..images)
        .map(|n| json!({"digest": format!("sha256:{:064x}", n + 1), "references": [format!("old/{n}:1")], "bytes": one}))
        .collect();
    serde_json::from_value(json!({"dry_run": dry, "images": list, "bytes": one * images as u64}))
        .unwrap()
}

/// A state of the card: the dry run, whether a clean-up is in flight, and the card (sentence, button, busy).
type Row<'a> = (
    Option<&'a DiskReclaimView>,
    bool,
    Option<(&'a str, &'a str, bool)>,
);

/// Every state the card can be in: no dry run read yet, one that takes nothing, one that takes two; each with no
/// clean-up in flight and with one.
#[test]
fn the_card_in_every_state() {
    let (none, two) = (view(0, true), view(2, true));
    let sentence = "would remove 2 images used by nothing, 338 MB. Every volume is kept.";
    let table: [Row<'_>; 6] = [
        (None, false, None),
        (None, true, None),
        (Some(&none), false, None),
        // Read again after the clean-up: nothing left, the card goes even before the answer is said.
        (Some(&none), true, None),
        (
            Some(&two),
            false,
            Some((sentence, "Remove 2 images", false)),
        ),
        (Some(&two), true, Some((sentence, "Removing…", true))),
    ];
    for (dry, busy, want) in table {
        let got = card(dry, busy);
        let got = got
            .as_ref()
            .map(|c| (c.sentence.as_str(), c.label.as_str(), c.busy));
        assert_eq!(
            got,
            want,
            "dry run {:?}, busy {busy}",
            dry.map(|d| d.images.len())
        );
    }
}

/// Every way the engine can answer, and what is said at the foot.
#[test]
fn what_is_said_for_every_answer() {
    let table: [(Result<DiskReclaimView, String>, &str); 4] = [
        (Ok(view(2, false)), "Removed 2 images, 338 MB"),
        (Ok(view(1, false)), "Removed 1 image, 169 MB"),
        (
            Ok(view(0, false)),
            "Nothing to remove: every image is in use",
        ),
        (
            Err("no containers engine is connected".to_owned()),
            "Nothing was removed: no containers engine is connected",
        ),
    ];
    for (answer, want) in table {
        assert_eq!(said(&answer), want);
    }
}
