#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day, evening};

/// Storyboard app-06.
#[test]
fn the_tab_lists_containers_as_list_rows_by_group() {
    let e = day();
    let page = containers(&e, false, NOW);
    assert_eq!(page.summary, "4 awake · 1 asleep · 196 MB");
    let said: Vec<String> = page
        .groups
        .iter()
        .flat_map(|g| {
            g.rows.iter().map(move |r| {
                format!(
                    "{} | {} {} | {} | {} | {} | {} | {}",
                    g.title,
                    r.look.glyph,
                    r.name,
                    r.look.word,
                    r.because,
                    r.engine,
                    r.address,
                    r.mem
                )
            })
        })
        .collect();
    assert_eq!(
        said,
        [
            "blog | ● blog-api-1 | awake | sleeps after 5m idle | blog-api | localhost:8081 | 60 MB",
            "blog | · blog-db-1 | asleep | wakes on a connection | postgres:17 | localhost:5432 | [64 MB]",
            "blog | ● blog-web-1 | awake | sleeps after 5m idle | node:22-alpine | localhost:3000 | 118 MB",
            "market | ● search | awake | sleeps in 4:12 | getmeili/meilisearch:v1.11 | search.market.doze | 9 MB",
            "On their own | ● happy_kare | awake |  | nginx | localhost:8080 | 9 MB",
        ]
    );
    let db = &page.groups[0].rows[1];
    assert!(db.on && !db.awake, "asleep is not off");
    assert_eq!((db.kind.as_str(), db.because_tone), ("container", "dim"));
    assert_eq!(page.groups[1].sub, "a stack · also on its own tab");
    let counts: Vec<(&str, Option<usize>)> = side(&e).iter().map(|s| (s.title, s.count)).collect();
    assert_eq!(
        counts,
        [
            ("Containers", Some(5)),
            ("Images", Some(7)),
            ("Volumes", Some(4)),
            ("Engine", None)
        ]
    );
}

/// Storyboard app-09.
#[test]
fn the_engine_page_says_its_state_and_offers_the_verb_that_fits() {
    let up = engine(&day(), NOW).unwrap();
    assert_eq!((up.pill.dot, up.pill.text.as_str()), ("g", "awake 41m"));
    assert_eq!(
        (up.detail.as_str(), up.verb),
        (
            "4 running · woke in 431 ms for docker start blog-web-1",
            Some("Sleep now…")
        )
    );
    assert_eq!(up.memory.now, "1.1 GB");
    assert_eq!(up.warm.window.as_deref(), Some("30 min"));
    assert!(
        up.warm.choices.is_empty(),
        "the engine cannot be told a window yet"
    );
    assert_eq!(up.version, "Version 0.1.2");
    let disk: Vec<(&str, &str)> = up.disk.iter().map(|d| (d.name, d.size.as_str())).collect();
    assert_eq!(
        disk,
        [
            ("Images", "2.7 GB"),
            ("Volumes", "2.6 GB"),
            ("Everything else", "1.5 GB")
        ]
    );
    let asleep = engine(&evening(), NOW).unwrap();
    assert_eq!(
        (asleep.pill.text.as_str(), asleep.verb),
        ("asleep 5h", Some("Wake"))
    );
    assert_eq!(engine(&EngineState::default(), NOW), None);
}

/// Storyboard app-07.
#[test]
fn a_containers_page_has_a_service_pages_cards() {
    let e = day();
    let p = container_page(&e, "blog-db-1", NOW).unwrap();
    assert_eq!((p.page.state.as_str(), p.dot), ("asleep", "z"));
    assert_eq!(
        (
            p.reach[0].k.as_str(),
            p.reach[0].v.as_str(),
            p.reach[0].copy.as_str(),
            p.reach[0].note.as_str()
        ),
        (
            "Address",
            "localhost:5432",
            "localhost:5432",
            "held while asleep"
        )
    );
    assert_eq!(p.sleep[0].v, "after 5m idle");
    assert_eq!(p.vitals[0].v, "0 now · 64 MB when it last ran");
    assert!(p.vitals[0].copy.is_empty());
    assert_eq!(container_page(&e, "nobody", NOW), None);
    let reach: Vec<(&str, &str)> = p
        .reach
        .iter()
        .map(|k| (k.k.as_str(), k.v.as_str()))
        .collect();
    assert_eq!(
        reach,
        [
            ("Address", "localhost:5432"),
            ("From containers", "db:5432"),
            ("Volume", "blog_pgdata → /var/lib/postgresql/data"),
        ]
    );
    let shelf = images(&e, NOW);
    assert_eq!(shelf.summary, "7 · 2.7 GB · 1.6 GB used by nothing");
    assert_eq!(
        shelf.clean.unwrap().1,
        "Remove 2 images",
        "the dry run is on the page before the button"
    );
    assert!(shelf.rows.iter().any(|r| r.translated));
    assert_eq!(volumes(&e).0, "4 · 2.6 GB");
    assert!(["arm64", "amd64"].contains(&host_arch()) || !host_arch().is_empty());
}

/// The ending seam: until doze-containers-view says how a container ended, the pill keeps the view's own words, and
/// an exit code is never read as a cause (137 is not "out of memory").
#[test]
fn an_ended_containers_pill_keeps_the_views_words_until_the_ending_function_lands() {
    let mut e = day();
    let c = e
        .containers
        .iter_mut()
        .find(|c| c.name == "happy_kare")
        .unwrap();
    c.phase = ContainerPhase::Exited;
    c.exit_code = Some(137);
    let p = container_page(&e, "happy_kare", NOW).unwrap();
    assert_eq!(p.pill, p.page.state);
    assert!(
        p.pill.contains("137") && !p.pill.contains("memory"),
        "{}",
        p.pill
    );
}
