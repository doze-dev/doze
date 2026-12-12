#![allow(clippy::unwrap_used)]

use doze_containers_proto::files::{DirEntry, DirListing, EntryKind};

use super::*;
use crate::Invocation;

const DAY: u64 = 86_400_000;

fn entry(kind: EntryKind, size: u64, mtime_secs: i64) -> DirEntry {
    DirEntry {
        name: "x".into(),
        kind,
        size,
        mode: 0o644,
        mtime_secs,
        link: None,
        leads_to: None,
    }
}

#[test]
fn the_size_column_says_a_files_size_and_nothing_of_a_folders() {
    let mut to_dir = entry(EntryKind::Link, 7, 0);
    to_dir.leads_to = Some(EntryKind::Dir);
    let mut to_file = entry(EntryKind::Link, 7, 0);
    to_file.leads_to = Some(EntryKind::File);
    let table = [
        (entry(EntryKind::File, 1536, 0), "1.5 KB"),
        (entry(EntryKind::File, 0, 0), "0 B"),
        (entry(EntryKind::Dir, 4096, 0), "—"),
        (to_dir, "—"),
        (to_file, ""),
        (entry(EntryKind::Other, 0, 0), ""),
    ];
    for (e, said) in table {
        assert_eq!(size(&e), said, "{e:?}");
    }
}

#[test]
fn the_modified_column_says_how_long_ago_and_nothing_for_an_unstamped_file() {
    let now = 1_797_000_000_000;
    let secs = |ms: u64| i64::try_from(ms / 1000).unwrap();
    assert_eq!(
        modified(&entry(EntryKind::File, 0, secs(now - 3 * 3_600_000)), now),
        "3 hours ago"
    );
    assert_eq!(
        modified(&entry(EntryKind::File, 0, secs(now - 2 * DAY)), now),
        "2 days ago"
    );
    assert_eq!(modified(&entry(EntryKind::File, 0, 0), now), "");
    assert_eq!(modified(&entry(EntryKind::File, 0, -5), now), "");
    assert_eq!(
        modified(&entry(EntryKind::File, 0, secs(now + 60_000)), now),
        "just now"
    );
}

#[test]
fn a_cut_listing_says_how_much_it_shows() {
    let mut l = DirListing {
        path: "/tmp".into(),
        entries: vec![entry(EntryKind::File, 0, 0); 2],
        total: 2,
    };
    assert_eq!(more(&l), None);
    l.total = 5002;
    assert_eq!(more(&l).unwrap(), "showing the first 2 of 5002 entries");
}

#[test]
fn the_refusals_name_the_container_and_the_update_step() {
    let (head, body) = asleep("blog-api-1");
    assert_eq!(
        head,
        "Containers is asleep: wake it to browse the files of blog-api-1."
    );
    assert!(body.contains("blog-api-1 stays as it is"));
    assert!(
        too_old(Invocation::doze())
            .1
            .contains("doze containers install")
    );
    assert!(too_old(Invocation::dzc()).1.contains("dzc install"));
}

#[test]
fn every_reason_for_no_text_is_a_sentence_of_its_own() {
    let cap = 256 * 1024;
    assert_eq!(
        NoText::TooBig(3 * 1024 * 1024).said(cap),
        "This file is 3.0 MB, larger than the 256 KB a preview shows. Save to Downloads to open it."
    );
    let all = [
        NoText::Binary,
        NoText::TooBig(1),
        NoText::NotAFile,
        NoText::Empty,
    ];
    let said: std::collections::BTreeSet<_> = all.iter().map(|n| n.said(cap)).collect();
    assert_eq!(said.len(), all.len());
    assert!(said.iter().all(|s| s.ends_with('.') && !s.contains("  ")));
    assert_eq!(
        saved("hosts (2)", 1229),
        "saved hosts (2) to Downloads · 1.2 KB"
    );
}
