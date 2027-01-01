use super::*;
use crate::model::Kind;
use crate::{Check, Stays, brief};
use std::time::{Duration, UNIX_EPOCH};

const SHUT: &str = "nothing listens on its port 5432 yet";

fn db(state: &str, first: &str) -> Instance {
    Instance {
        name: "db".into(),
        kind: Kind::Container,
        state: State::parse(state),
        idle_since: Some(UNIX_EPOCH),
        first_start: FirstStart::parse(first),
        ..Instance::default()
    }
}

fn shut(state: &str) -> Instance {
    let check = Check {
        id: FIRST_START.into(),
        title: SHUT.into(),
        ..Check::default()
    };
    Instance {
        checks: vec![check],
        ..db(state, "at_work")
    }
}

fn api() -> Instance {
    Instance {
        name: "api".into(),
        kind: Kind::App,
        state: State::Booting,
        needs: vec!["db".into()],
        doing: Some(crate::Pulling {
            said: format!(
                "db may still be setting itself up: {SHUT} (done all the same? `doze up --as-is db`)"
            ),
            since: None,
        }),
        ..Instance::default()
    }
}

/// It works, and nobody can use it: it is waking, whatever its phase, and is not said to sleep soon.
#[test]
fn one_at_work_on_its_first_start_is_waking() {
    let now = UNIX_EPOCH + Duration::from_secs(9);
    let snap = Snapshot {
        idle_timeout: Duration::from_secs(300),
        ..Snapshot::default()
    };
    for v in [shut("idle"), shut("active"), shut("booting")] {
        assert_eq!(look(&v), Look::Waking);
        assert_eq!(brief(&v, &snap, now), SETS_UP);
        assert_eq!(crate::unwell(&v), None, "it works at it: no fault");
        let long = format!("{SETS_UP} · {SHUT}");
        assert_eq!(crate::because(&v, &snap, now), long);
        assert_eq!(crate::note(&v, snap.idle_timeout, now).text, long);
        assert!(crate::what(&v, &snap, now).contains(SETS_UP));
        let shared = Instance {
            shared: Some("postgres-18".into()),
            ..v
        };
        assert_eq!(look(&shared), Look::Waking);
        assert_eq!(brief(&shared, &snap, now), SETS_UP);
    }
    assert_eq!(brief(&db("booting", "at_work"), &snap, now), SETS_UP);
    // Awake for others, and only not seen to finish; or off, or asleep.
    let seen = db("idle", "unfinished");
    assert_eq!(look(&seen), Look::Dozing);
    assert!(!brief(&seen, &snap, now).contains("sleeps in"));
    assert!(
        !crate::note(&seen, snap.idle_timeout, now)
            .text
            .contains("sleeps in")
    );
    assert_eq!(look(&db("reaped", "")), Look::Asleep);
    let off = Instance {
        disabled: true,
        ..shut("idle")
    };
    assert_eq!(look(&off), Look::Off);
}

/// A connection does not wake it, whatever it is.
#[test]
fn one_whose_first_start_was_cut_says_that_no_connection_wakes_it() {
    let snap = Snapshot::default();
    let long =
        "no connection wakes it: its first start was cut off, and `doze up` says what can be done";
    for shared in [None, Some("postgres-18".to_owned())] {
        let cut = |state: &str| Instance {
            first_start_cut: true,
            shared: shared.clone(),
            ..db(state, "")
        };
        let says = |v: &Instance| crate::because(v, &snap, UNIX_EPOCH);
        assert_eq!(says(&cut("reaped")), long);
        let short = brief(&cut("reaped"), &snap, UNIX_EPOCH);
        assert!(
            long.starts_with(&short) && !short.contains("doze"),
            "{short}"
        );
        // One that runs, or is off, has its own words.
        let mut off = cut("reaped");
        off.disabled = true;
        for other in [cut("active"), cut("booting"), off] {
            assert!(!says(&other).contains("cut off"), "{other:?}");
        }
    }
}

/// A row has no room for the ways out, and a page has.
#[test]
fn a_row_says_shortly_what_it_waits_for() {
    let snap = Snapshot {
        instances: vec![api(), shut("idle")],
        ..Snapshot::default()
    };
    let now = UNIX_EPOCH;
    assert_eq!(
        brief(&api(), &snap, now),
        "waits for db, which is setting itself up"
    );
    assert!(crate::because(&api(), &snap, now).contains("doze up --as-is db"));
}

#[test]
fn a_row_names_no_command_where_a_switch_is() {
    let one = |stays: &str| Instance {
        name: "worker".into(),
        kind: Kind::App,
        always_on: true,
        stays: Stays::parse(stays),
        ..Instance::default()
    };
    for (stays, said) in [
        ("first_use", "wakes with the project's first use"),
        ("no_port", "no visit wakes it"),
        ("told", "only a connection to it wakes it"),
    ] {
        let snap = Snapshot {
            instances: vec![one(stays)],
            ..Snapshot::default()
        };
        assert_eq!(brief(&one(stays), &snap, UNIX_EPOCH), said);
        assert!(crate::because(&one(stays), &snap, UNIX_EPOCH).contains("doze wake worker"));
    }
    let said =
        "runs with older files: a.json changes after each of its starts (doze restart worker)";
    let short = "runs with older files: a.json changes after each of its starts";
    assert_eq!(crate::without_command(said, "worker"), short);
    assert_eq!(crate::without_command(said, "work"), said);
}
