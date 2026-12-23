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
            "blog | ● blog-api-1 | awake | sleeps after 5m idle | blog-api | api.blog.containers.doze:8081 | 60 MB",
            "blog | · blog-db-1 | asleep | wakes on a connection | postgres:17 | db.blog.containers.doze:5432 | 64 MB when it slept",
            "blog | ● blog-web-1 | awake | sleeps after 5m idle | node:22-alpine | web.blog.containers.doze:3000 | 118 MB",
            "market | ● search | awake | sleeps in 4:12 | getmeili/meilisearch:v1.11 | search.market.doze | 9 MB",
            "On their own | ● happy_kare | awake |  | nginx | happy-kare.containers.doze +1 | 9 MB",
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
            "4 awake · 1 asleep · woke in 431 ms for docker start blog-web-1",
            Some(EngineVerb::Sleep { asks: true })
        )
    );
    assert_eq!(up.memory.now, "1.1 GB");
    assert_eq!(up.warm.window.as_deref(), Some("30 min"));
    let on: Vec<&str> = up
        .warm
        .choices
        .iter()
        .filter(|c| c.1)
        .map(|c| c.0)
        .collect();
    assert_eq!((up.warm.choices.len(), on), (5, vec!["30 min"]));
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
        ("asleep 5h", Some(EngineVerb::Wake))
    );
    // The words are the verb's own, and what a button does never hangs on them.
    assert_eq!(EngineVerb::Sleep { asks: true }.label(), "Sleep now…");
    assert_eq!(EngineVerb::Sleep { asks: false }.label(), "Sleep now");
    assert_eq!(EngineVerb::Wake.label(), "Wake");
    assert!(EngineVerb::Sleep { asks: false }.sleeps() && !EngineVerb::Wake.sleeps());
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
            "db.blog.containers.doze:5432",
            "db.blog.containers.doze:5432",
            "held while asleep: a connection wakes it"
        )
    );
    assert_eq!(p.sleep[0].v, "after 5m idle");
    assert_eq!(p.vitals[0].v, "0 now · 64 MB when it slept");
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
            ("Address", "db.blog.containers.doze:5432"),
            ("Published", "localhost:5432 → 5432"),
            (
                "Connect",
                "psql -h db.blog.containers.doze -p 5432 -U postgres"
            ),
            ("Listening on", "5432"),
            ("From containers", "db:5432"),
            ("Volume", "blog_pgdata → /var/lib/postgresql/data"),
        ]
    );
    let shelf = images(&e, NOW, false);
    assert_eq!(shelf.summary, "7 · 2.7 GB · 1.6 GB used by nothing");
    assert_eq!(
        shelf.clean.unwrap().label,
        "Remove 2 images",
        "the dry run is on the page before the button"
    );
    assert!(shelf.rows.iter().any(|r| r.translated));
    assert_eq!(volumes(&e).0, "4 · 2.6 GB");
    assert!(["arm64", "amd64"].contains(&host_arch()) || !host_arch().is_empty());
}

/// How a container ended is said by name on its pill, from doze-containers-view: 137 alone is `killed`, never "out
/// of memory"; that is said only when the engine says the kernel killed it for memory (`oom`).
#[test]
fn an_ended_containers_pill_names_how_it_ended() {
    let mut e = day();
    let c = e
        .containers
        .iter_mut()
        .find(|c| c.name == "happy_kare")
        .unwrap();
    c.phase = ContainerPhase::Exited;
    c.exit_code = Some(137);
    let p = container_page(&e, "happy_kare", NOW).unwrap();
    assert_eq!(p.pill, "killed (137)");
    assert_eq!(p.pill, p.page.state);
    let row = |e: &EngineState| {
        containers(e, true, NOW)
            .groups
            .iter()
            .flat_map(|g| g.rows.clone())
            .find(|r| r.name == "happy_kare")
            .unwrap()
    };
    assert_eq!(row(&e).look.word, "killed");
    let c = e
        .containers
        .iter_mut()
        .find(|c| c.name == "happy_kare")
        .unwrap();
    c.oom = Some(true);
    let p = container_page(&e, "happy_kare", NOW).unwrap();
    assert_eq!(p.pill, "out of memory (137)");
    assert_eq!(
        p.page.sentence,
        "It ran out of memory and was killed (137). Nothing wakes a stopped container."
    );
    let c = e
        .containers
        .iter_mut()
        .find(|c| c.name == "happy_kare")
        .unwrap();
    (c.oom, c.exit_code, c.stopped_by) = (Some(false), Some(0), Some("docker stop".into()));
    let p = container_page(&e, "happy_kare", NOW).unwrap();
    assert_eq!(p.pill, "stopped (0)");
    assert_eq!(
        (row(&e).look.word, row(&e).because.as_str()),
        ("stopped", "by docker stop")
    );
}

/// A container's page names the group the list shows it under (its breadcrumb), and offers Sleep now to an awake one
/// a connection wakes again, a stack's too (its stack's daemon is asked); a sleeping one is Wake first, never "stopped".
/// A stack's is turned off where one of the person's own is stopped, and once its stack turned it off only turned on.
#[test]
fn a_containers_page_names_its_group_and_the_verbs_its_state_allows() {
    use doze_containers_view::page::Verb;
    let e = day();
    let at = |name: &str| container_page(&e, name, NOW).unwrap();
    let table: [(&str, &str, &[Verb]); 4] = [
        (
            "blog-web-1",
            "blog",
            &[Verb::Sleep, Verb::Stop, Verb::Remove],
        ),
        (
            "happy_kare",
            "On their own",
            &[Verb::Sleep, Verb::Stop, Verb::Remove],
        ),
        (
            "search",
            "market",
            &[Verb::Sleep, Verb::TurnOff, Verb::Remove],
        ),
        ("blog-db-1", "blog", &[Verb::Wake, Verb::Stop, Verb::Remove]),
    ];
    for (name, group, verbs) in table {
        let p = at(name);
        assert_eq!(
            (p.group.as_str(), p.page.verbs.as_slice()),
            (group, verbs),
            "{name}"
        );
    }
    let mut off = day();
    off.stack_off.push("search".into());
    let p = container_page(&off, "search", NOW).unwrap();
    assert_eq!(
        (
            p.page.verbs.as_slice(),
            p.page.state.as_str(),
            p.pill.as_str()
        ),
        (&[Verb::TurnOn, Verb::Remove][..], "off", "off")
    );
    let asleep = at("blog-db-1");
    assert_eq!(
        (asleep.page.card.as_str(), asleep.pill.as_str()),
        ("Asleep", "asleep")
    );
    let listed = containers(&e, false, NOW);
    let row = crate::containers::filter::row(&listed, "blog-db-1").unwrap();
    assert!(
        row.on,
        "a sleeping container's switch stays on: asleep is not off"
    );
}
