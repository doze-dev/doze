#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day, stopped};
use crate::containers::{containers, filter::names};

fn shown(e: &EngineState, chosen: Option<Status>, sort: Sort) -> Vec<String> {
    names(&arrange(containers(e, true, NOW), e, (chosen, sort), NOW))
}

#[test]
fn a_header_pressed_again_reverses_and_its_arrow_says_which_way() {
    let s = Sort::default();
    assert_eq!((s.by, s.reversed), (SortBy::Name, false));
    let m = s.pressed(SortBy::Memory);
    assert_eq!(
        (m.by, m.reversed),
        (SortBy::Memory, false),
        "a new column starts its own way"
    );
    assert!(m.pressed(SortBy::Memory).reversed);
    assert!(!m.pressed(SortBy::Memory).pressed(SortBy::Memory).reversed);
    assert!(!m.pressed(SortBy::Memory).pressed(SortBy::Name).reversed);
    for (sort, by, arrow) in [
        (s, SortBy::Name, "↑"),
        (s.pressed(SortBy::Name), SortBy::Name, "↓"),
        (m, SortBy::Memory, "↓"),
        (m.pressed(SortBy::Memory), SortBy::Memory, "↑"),
        (m, SortBy::Name, ""),
    ] {
        assert_eq!(sort.arrow(by), arrow, "{sort:?} {by:?}");
    }
    let titles: Vec<&str> = [SortBy::Name, SortBy::Memory, SortBy::Created]
        .map(SortBy::title)
        .to_vec();
    assert_eq!(titles, ["Name", "Memory", "Created"]);
}

#[test]
fn rows_are_ordered_inside_their_groups() {
    let e = day();
    let by = |b| Sort::default().pressed(b);
    assert_eq!(
        shown(&e, None, Sort::default()),
        [
            "blog-api-1",
            "blog-db-1",
            "blog-web-1",
            "search",
            "happy_kare"
        ]
    );
    assert_eq!(
        shown(&e, None, by(SortBy::Name)),
        [
            "blog-web-1",
            "blog-db-1",
            "blog-api-1",
            "search",
            "happy_kare"
        ],
        "the groups keep their places"
    );
    assert_eq!(
        shown(&e, None, by(SortBy::Memory)),
        [
            "blog-web-1",
            "blog-api-1",
            "blog-db-1",
            "search",
            "happy_kare"
        ],
        "the most held now first; an asleep one holds nothing now"
    );
    let mut young = day();
    young
        .containers
        .iter_mut()
        .find(|c| c.name == "blog-db-1")
        .unwrap()
        .created_ms = NOW - 1_000;
    assert_eq!(
        shown(&young, None, by(SortBy::Created))[0],
        "blog-db-1",
        "the newest first"
    );
    let p = arrange(containers(&e, false, NOW), &e, (None, Sort::default()), NOW);
    assert_eq!(p.groups[0].rows[0].up, "2d", "the Created cell");
}

#[test]
fn the_filters_say_their_counts_and_narrow_the_list() {
    let e = stopped();
    let said: Vec<(String, bool)> = chips(&e, None)
        .into_iter()
        .map(|c| (c.label, c.on))
        .collect();
    assert_eq!(
        said,
        [
            ("All 5".to_owned(), true),
            ("Awake 3".to_owned(), false),
            ("Asleep 1".to_owned(), false),
            ("Failed 1".to_owned(), false),
        ],
        "a status with nothing is not offered"
    );
    assert_eq!(
        shown(&e, Some(Status::Asleep), Sort::default()),
        ["blog-db-1"]
    );
    assert_eq!(
        shown(&e, Some(Status::Failed), Sort::default()),
        ["blog-api-1"],
        "a stopped filter shows them"
    );
    assert!(
        shown(&e, None, Sort::default()).contains(&"blog-api-1".to_owned()),
        "All shows the stopped ones too"
    );
    assert_eq!(
        effective(&e, Some(Status::Stopped)),
        None,
        "a filter with nothing left under it is All again"
    );
    assert_eq!(
        shown(&e, Some(Status::Stopped), Sort::default()).len(),
        5,
        "All: every one, as its count says"
    );
    assert!(chips(&e, Some(Status::Asleep))[2].on);
}

#[test]
fn no_filters_while_everything_is_in_one_state() {
    let mut e = day();
    e.containers.retain(|c| c.name != "blog-db-1");
    assert!(chips(&e, None).is_empty());
}

/// The filter alone says what shows (owner, 2026-12-14): a container stopped cleanly is under All and Stopped, not
/// under Asleep, and each filter's count is the rows it shows.
#[test]
fn all_shows_the_stopped_and_each_count_is_its_rows() {
    let mut e = day();
    let c = e
        .containers
        .iter_mut()
        .find(|c| c.name == "search")
        .unwrap();
    c.phase = doze_containers_client::control::ContainerPhase::Exited;
    c.exit_code = Some(0);
    c.memory_bytes = None;
    assert_eq!(Status::of(c), Status::Stopped);
    let ended = c.clone();
    let under = |s: Option<Status>| shown(&e, s, Sort::default());
    assert!(under(None).contains(&"search".to_owned()), "All");
    assert_eq!(under(Some(Status::Stopped)), ["search"]);
    assert!(!under(Some(Status::Asleep)).contains(&"search".to_owned()));
    for chip in chips(&e, None) {
        let count: usize = chip.label.rsplit(' ').next().unwrap().parse().unwrap();
        assert_eq!(
            count,
            under(chip.status).len(),
            "{}: its count is the rows it shows",
            chip.label
        );
    }
    let summary = crate::containers::containers(&e, true, NOW).summary;
    assert!(
        summary.starts_with("3 awake · 1 asleep · 1 stopped ·"),
        "{summary}"
    );
    let mut failed = crate::containers::fixtures::stopped();
    for c in &mut failed.containers {
        if c.name == ended.name {
            *c = ended.clone();
        }
    }
    let summary = crate::containers::containers(&failed, true, NOW).summary;
    for chip in chips(&failed, None).into_iter().skip(1) {
        let (word, n) = chip.label.rsplit_once(' ').unwrap();
        let said = format!("{n} {}", word.to_lowercase());
        assert!(
            summary.contains(&said),
            "the summary says {said} as its filter does: {summary}"
        );
    }
}
