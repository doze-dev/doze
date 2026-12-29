//! What a stack or the containers engine said last, once it does not answer: said as how it was, in no colour, with no
//! countdown and nothing that would be sent to nobody.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use doze_control::{InstanceView, Timestamp};
use doze_desk::attention::{Attention, StackFacts, stack_items};
use doze_desk::containers::{self, fixtures, last_word};
use doze_desk::still_runs::StillRuns;
use doze_desk::{Conn, StackKey, StackView, overview, pulse};
use serde_json::json;

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_793_973_600)
}

/// shop: web awake for an hour, db soon to sleep, api on its way up.
fn shop() -> StackView {
    let at = |ago| Timestamp::from_system_time(now() - Duration::from_secs(ago));
    let mut st = StackView::new(StackKey::new("/h/projects/shop-1"));
    (st.name, st.dir, st.running) = ("shop".into(), "/code/shop".into(), true);
    st.idle_timeout = Duration::from_secs(300);
    st.link.conn = Conn::Live;
    let all = json!([
        {"name": "web", "kind": "app", "state": "active", "conns": 2, "started_at": at(3600)},
        {"name": "db", "kind": "module", "state": "idle", "idle_since": at(120), "started_at": at(3600)},
        {"name": "api", "kind": "app", "state": "booting"},
    ]);
    st.instances = Arc::new(serde_json::from_value::<Vec<InstanceView>>(all).unwrap());
    st
}

/// The same, a minute after its daemon stopped answering.
fn silent() -> StackView {
    let mut st = shop();
    st.link.conn = Conn::Down;
    st.link.down_since = Some(now() - Duration::from_secs(60));
    st
}

#[test]
fn the_rows_of_a_stack_that_does_not_answer_say_how_it_was() {
    let live = overview::home(&shop(), now());
    let said = |h: &overview::Home| -> Vec<(String, &'static str, bool)> {
        let rows = h.groups.iter().flat_map(|g| &g.rows);
        rows.map(|r| (r.look.word.to_owned(), r.look.tone, r.frozen))
            .collect()
    };
    assert!(
        said(&live)
            .iter()
            .all(|(w, _, frozen)| !w.starts_with("was") && !frozen)
    );
    let lost = overview::home(&silent(), now());
    let mut rows = said(&lost);
    rows.sort();
    assert_eq!(
        rows,
        [
            ("was awake".to_owned(), "dim", true),
            ("was dozing".to_owned(), "dim", true),
            ("was waking".to_owned(), "dim", true),
        ]
    );
    let all = |h: &overview::Home| serde_json::to_string(&h.groups).unwrap();
    assert!(all(&live).contains("sleeps in"), "{}", all(&live));
    assert!(!all(&lost).contains("sleeps in"), "{}", all(&lost));
}

/// A start that hangs has a name: the command, and for how long.
#[test]
fn a_row_says_what_its_start_is_at() {
    let mut st = shop();
    let since = Timestamp::from_system_time(now() - Duration::from_secs(180));
    Arc::make_mut(&mut st.instances)[2].doing = serde_json::from_value(
        json!({"said": "running on_ready: bun run migrate", "since": since}),
    )
    .unwrap();
    let api = |st: &StackView| {
        let h = overview::home(st, now());
        let mut rows = h.groups.into_iter().flat_map(|g| g.rows);
        rows.find(|r| r.name == "api").unwrap().because
    };
    assert_eq!(api(&st), "running on_ready: bun run migrate · 3m");
}

#[test]
fn the_status_bar_does_not_count_what_was_awake() {
    let bar = |st: StackView| {
        let line = containers::status::StatusLine::default();
        let b = pulse::bar((&[st], 0), &line, (&[], &[]), &Attention::default(), now());
        b.segs[0].value.clone()
    };
    assert_eq!(bar(shop()), "1 up · 2 awake");
    assert_eq!(bar(silent()), "1 up · does not answer");
}

#[test]
fn a_folder_that_does_not_answer_is_said_to_need_the_person() {
    let mut st = shop();
    let folder = |st: &StackView| {
        let items = stack_items(st, &StackFacts::default(), now());
        items.into_iter().find(|i| i.kind == "folder")
    };
    assert_eq!(folder(&st), None);
    Arc::make_mut(&mut st.folder).silent = Some(now());
    let it = folder(&st).unwrap();
    assert_eq!(it.title, "The folder of shop does not answer");
    assert!(it.detail.contains("/code/shop") && it.detail.contains("disk"));
    assert_eq!(it.beside(), "", "its title names the stack");
}

#[test]
fn the_containers_of_an_engine_that_hangs_say_how_they_were() {
    let page = |name: &str| {
        let e = fixtures::named(name).unwrap();
        let mut p = containers::containers(&e, true, fixtures::NOW);
        last_word::list(&mut p, &e);
        p
    };
    let day = page("day");
    let hangs = page("hangs");
    let rows = |p: &containers::ListPage| -> Vec<overview::Row> {
        p.groups.iter().flat_map(|g| g.rows.clone()).collect()
    };
    assert!(
        rows(&day)
            .iter()
            .any(|r| r.look.word == "awake" && !r.frozen)
    );
    for r in rows(&hangs) {
        assert!(
            !["awake", "asleep", "waking"].contains(&r.look.word),
            "{r:?}"
        );
        assert_eq!(
            (r.look.tone, r.because.as_str(), r.frozen),
            ("dim", "", true)
        );
    }
    assert!(
        hangs.summary.contains("awake") && hangs.summary.contains("were"),
        "{}",
        hangs.summary
    );
    // Nothing to press that would be sent to nobody.
    assert!(
        hangs
            .groups
            .iter()
            .filter_map(|g| g.project.as_ref())
            .all(|p| p.start.is_empty() && p.stop.is_empty())
    );
}

/// A pause is no reason to lose what is not saved: ending it is offered once it has lasted.
#[test]
fn ending_a_stack_is_offered_only_after_a_while() {
    let offered = |secs| {
        let mut st = silent();
        st.link.down_since = Some(now() - Duration::from_secs(secs));
        let items = stack_items(&st, &StackFacts::default(), now());
        let it = items.iter().find(|i| i.kind == "daemon").unwrap();
        let banner = overview::banner(&st, now());
        assert!(banner.since.is_some(), "it is said to not answer");
        assert_eq!(banner.ends, !it.fixes.is_empty());
        banner.ends
    };
    assert!(!offered(9));
    assert!(offered(10));
}

/// After a stop that left something running each row says what doze knows of its block, and "unknown" only of one that it
/// could not say.
#[test]
fn the_rows_of_a_stack_not_all_stopped_say_what_is_known_of_each() {
    let of = |db: &str, api: &str| {
        let all = json!({"data": {"services": [
            {"name": "db", "group": "container", "state": db, "left": "its container x-db is left running"},
            {"name": "api", "group": "app", "state": api},
        ]}});
        all.to_string()
    };
    let shape = overview::Shape::read(Some(&of("stopped", "stopped")));
    let words = |known: Option<&str>| -> Vec<(String, &str, String)> {
        let mut st = shop();
        st.running = false;
        st.still_runs = Some(Arc::new(StillRuns::read(known)));
        let h = overview::stopped_home(&st, &shape, now());
        let rows = h.groups.into_iter().flat_map(|g| g.rows);
        let mut all: Vec<_> = rows.map(|r| (r.name, r.look.word, r.because)).collect();
        all.sort();
        all
    };
    let known = words(Some(&of("running", "stopped")));
    assert_eq!((known[0].1, known[1].1), ("stopped", "still runs"));
    assert_eq!(known[1].2, "its container x-db is left running");
    assert_eq!(words(Some(&of("unknown", "stopped")))[1].1, "unknown");
    // doze did not answer, or a daemon answered.
    for nobody in [None, Some(of("active", "idle"))] {
        let all = words(nobody.as_deref());
        assert!(all.iter().all(|r| r.1 == "unknown"), "{all:?}");
    }
}

/// The list's filters too say how many were awake, and a button that would ask nobody says why.
#[test]
fn the_filters_and_buttons_of_an_engine_that_hangs_say_so() {
    let e = fixtures::named("hangs").unwrap();
    let chips = containers::order::chips(&e, None);
    let labels: Vec<&str> = chips.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["All 5", "4 were awake", "1 was asleep"]);
    let mut p = containers::containers(&e, true, fixtures::NOW);
    last_word::list(&mut p, &e);
    let mut projects = p.groups.iter().filter_map(|g| g.project.as_ref());
    assert!(projects.all(|p| p.silent));
}
