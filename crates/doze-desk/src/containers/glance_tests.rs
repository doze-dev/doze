#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::containers::Reach;
use crate::containers::fixtures::{NOW, absent, awake_empty, day, day_one, evening, uninstalled};

fn engine(g: Glance) -> (Vitals, bool, usize, Vec<GlanceRow>) {
    match g {
        Glance::Engine {
            pulse,
            asleep,
            all,
            rows,
            ..
        } => (pulse, asleep, all, rows),
        Glance::Absent { state, .. } => panic!("no engine: {state}"),
    }
}

/// What the section says, flat, for the table: the header's state, its note, what it offers (`All N`, `Open`,
/// `Set up`), how many rows, and the invitation's command and address when it shows.
type Said = (String, String, String, usize, Option<(String, String)>);

fn said(g: &Glance) -> Said {
    let inv = |i: &Invite| {
        assert_eq!(i.words, "None yet. Run any image and it gets a name:");
        (i.command.clone(), i.address.clone())
    };
    match g {
        Glance::Absent {
            state,
            note,
            offer,
            invite,
        } => (
            format!("engine {state}"),
            note.clone(),
            match offer {
                Offer::SetUp => "Set up".to_owned(),
                Offer::Open => "Open".to_owned(),
            },
            0,
            Some(inv(invite)),
        ),
        Glance::Engine {
            pulse,
            all,
            rows,
            invite,
            ..
        } => (
            format!("engine {}", pulse.state),
            String::new(),
            if *all == 0 {
                "Open".to_owned()
            } else {
                format!("All {all}")
            },
            rows.len(),
            invite.as_ref().map(inv),
        ),
    }
}

/// The section in each state of the engine, as a table: no engine set up, uninstalled on purpose, set up and not
/// running, asleep with no container, awake with no container, and with containers. Every empty state shows the one
/// invitation (so the section keeps a row's height), and only an engine holding containers says `All N`.
#[test]
fn every_empty_state_says_why_and_invites_and_only_containers_say_all() {
    let run = Some((
        "doze containers run --name nginx nginx".to_owned(),
        "nginx.containers.doze".to_owned(),
    ));
    let table: [(&str, EngineState, &str, &str, &str, usize, bool); 6] = [
        (
            "absent",
            absent(Reach::NoEngine),
            "engine not set up",
            "",
            "Set up",
            0,
            true,
        ),
        (
            "uninstalled on purpose",
            uninstalled(),
            "engine uninstalled",
            "you removed it on 2026-12-11",
            "Set up",
            0,
            true,
        ),
        (
            "not running",
            absent(Reach::Stopped),
            "engine not running",
            "starts when a container is run",
            "Open",
            0,
            true,
        ),
        (
            "asleep, none",
            day_one(),
            "engine asleep",
            "",
            "Open",
            0,
            true,
        ),
        (
            "awake, none",
            awake_empty(),
            "engine awake",
            "",
            "Open",
            0,
            true,
        ),
        (
            "containers",
            day(),
            "engine awake",
            "",
            "All 5",
            SHOWN,
            false,
        ),
    ];
    for (case, e, state, note, offer, rows, invited) in table {
        let (s, n, o, r, i) = said(&glance(&e, NOW));
        assert!(s.starts_with(state), "{case}: {s}");
        assert_eq!((n.as_str(), o.as_str(), r), (note, offer, rows), "{case}");
        assert_eq!(i, if invited { run.clone() } else { None }, "{case}");
    }
}

#[test]
fn home_shows_a_few_containers_awake_first_with_what_each_is_part_of() {
    let (pulse, asleep, all, rows) = engine(glance(&day(), NOW));
    assert!(!asleep);
    assert_eq!(all, 5);
    assert_eq!(rows.len(), SHOWN);
    assert!(rows.iter().all(|r| r.row.awake), "{rows:?}");
    assert!(pulse.state.starts_with("awake"), "{}", pulse.state);
    let parts: Vec<&str> = rows.iter().map(|r| r.part.as_str()).collect();
    assert!(parts.contains(&"blog · compose"), "{parts:?}");
    assert!(parts.contains(&"market · stack"), "{parts:?}");
    assert!(parts.contains(&"on its own"), "{parts:?}");
}

#[test]
fn an_asleep_engine_still_shows_its_containers_and_no_engine_is_an_invitation() {
    let (pulse, asleep, all, rows) = engine(glance(&evening(), NOW));
    assert!(asleep);
    assert!(pulse.state.starts_with("asleep"), "{}", pulse.state);
    assert_eq!(all, rows.len());
    assert!(!rows.is_empty());
    assert!(matches!(
        glance(&EngineState::default(), NOW),
        Glance::Absent { .. }
    ));
}

fn r(name: &str, awake: bool) -> GlanceRow {
    GlanceRow {
        row: Row {
            name: name.to_owned(),
            awake,
            ..Row::default()
        },
        part: String::new(),
    }
}

/// What the screen lists (each container and whether it is awake), and the names Home shows.
type Case = (&'static [(&'static str, bool)], &'static [&'static str]);

/// The rows Home picks, as a table: what the screen lists (in its order, awake or not), and what Home shows.
#[test]
fn home_picks_awake_first_in_the_screens_order_and_at_most_four() {
    let table: &[Case] = &[
        (&[], &[]),
        (&[("a", false)], &["a"]),
        (&[("a", false), ("b", true)], &["b", "a"]),
        (
            &[("a", false), ("b", true), ("c", false), ("d", true)],
            &["b", "d", "a", "c"],
        ),
        (
            &[
                ("a", true),
                ("b", true),
                ("c", true),
                ("d", true),
                ("e", true),
            ],
            &["a", "b", "c", "d"],
        ),
        (
            &[
                ("a", false),
                ("b", false),
                ("c", false),
                ("d", false),
                ("e", true),
            ],
            &["e", "a", "b", "c"],
        ),
    ];
    for (listed, shown) in table {
        let mut rows: Vec<GlanceRow> = listed.iter().map(|(n, a)| r(n, *a)).collect();
        pick(&mut rows);
        let got: Vec<&str> = rows.iter().map(|g| g.row.name.as_str()).collect();
        assert_eq!(&got, shown, "listed {listed:?}");
    }
}

#[test]
fn the_arrow_keys_walk_the_stacks_then_the_containers_and_stop_at_each_end() {
    let (_, _, _, rows) = engine(glance(&day(), NOW));
    let g = glance(&day(), NOW);
    let keys = keys(["/s/market", "/s/acme"].into_iter(), &g);
    assert_eq!(keys.len(), 2 + rows.len());
    let last = keys.last().unwrap().clone();
    assert_eq!(
        container(&last),
        Some(rows.last().unwrap().row.name.as_str())
    );
    assert_eq!(container("/s/market"), None);
    // (from, by, to)
    let table: &[(Option<&str>, isize, &str)] = &[
        (None, 1, "/s/market"),
        (Some("gone"), 1, "/s/market"),
        (Some("/s/market"), -1, "/s/market"),
        (Some("/s/market"), 1, "/s/acme"),
        (Some("/s/acme"), 1, &keys[2]),
        (Some(&keys[2]), -1, "/s/acme"),
        (Some(&last), 1, &last),
    ];
    for (from, by, to) in table {
        assert_eq!(
            step(&keys, *from, *by).as_deref(),
            Some(*to),
            "{from:?} {by}"
        );
    }
    assert_eq!(step(&[], None, 1), None);
    let invite = glance(&EngineState::default(), NOW);
    assert_eq!(keys_of_invite(&invite), ["/s/market"]);
}

fn keys_of_invite(g: &Glance) -> Vec<String> {
    keys(["/s/market"].into_iter(), g)
}

#[test]
fn the_machine_line_says_the_engine_only_when_something_is_wrong() {
    use crate::containers::EngineLine;
    for (dot, said) in [
        ("g", false),
        ("z", false),
        ("b", false),
        ("y", true),
        ("r", true),
    ] {
        let e = EngineLine {
            dot,
            text: String::new(),
        };
        assert_eq!(e.on_machine_line(), said, "{dot}");
    }
}
