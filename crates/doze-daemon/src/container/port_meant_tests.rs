//! A block with the wrong `port`, against the scripted engine: what is noted of the ports that do listen, and what a
//! corrected block makes of it. The block says 5432 throughout, and its program listens on 5433.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::super::first_port::tests::{BLOCK, CHECK, began, engine_with, its, mark, next};
use super::super::reset_tests::*;
use super::super::unfinished::{Came, Copies};
use super::*;
use std::sync::Arc;

const OTHER: &[u16] = &[5433];

/// The same state folder, with the block corrected to `port`.
fn corrected(s: &Scratch, was: &ContainerPlanner, plus: &str, port: u16) -> Arc<ContainerPlanner> {
    let block = BLOCK
        .replace("PLUS", plus)
        .replace("5432", &port.to_string());
    Arc::new(ContainerPlanner {
        eyes: was.eyes,
        ..ContainerPlanner::clone(&planner(&s.0, &block))
    })
}

/// Awake by its check, or late where its port is the check, listening on another port.
fn awake(s: &Scratch, plus: &str) -> Arc<ContainerPlanner> {
    let p = began(s, plus, true);
    if plus == CHECK {
        let _fake = engine_with(s, &its("running", 5, "ready", Some(OTHER)));
        p.is_awake_by_its_check();
    } else {
        let _fake = engine_with(s, &its("running", 5, "not-ready", Some(OTHER)));
        p.is_late();
    }
    p
}

#[test]
fn a_corrected_port_counts_the_ones_that_were_open() {
    for plus in [CHECK, "", "ready = tcp()"] {
        for (port, whole) in [(5433, true), (5434, false)] {
            // Stopped, and corrected before or after its next start was refused.
            for refused_first in [false, true] {
                let s = Scratch::new("pm-corrected");
                let was = awake(&s, plus);
                let row = format!("{plus:?} {port} {refused_first}");
                if refused_first {
                    assert!(next(&s, &was, None).is_some(), "{row}");
                }
                let now = corrected(&s, &was, plus, port);
                assert_eq!(now.noted_unfinished().is_some(), refused_first && !whole);
                assert_eq!(next(&s, &now, None).is_none(), whole, "{row}");
                assert_eq!(mark(&now).settled, whole, "{row}");
            }
        }
    }
}

/// Before its time is over too, once its check has passed: Ctrl-C, and corrected.
#[test]
fn the_ports_are_noted_as_soon_as_its_check_has_passed() {
    for passed in [false, true] {
        let s = Scratch::new("pm-early");
        let p = began(&s, CHECK, true);
        p.began.passed.store(passed, Ordering::Relaxed);
        {
            let _fake = engine_with(&s, &its("running", 5, "starting", Some(OTHER)));
            p.looks_at_ports();
        }
        assert_eq!(mark(&p).opened, if passed { OTHER } else { &[] });
        let it = next(&s, &corrected(&s, &p, CHECK, 5433), None);
        assert_eq!(it.is_none(), passed, "its check passed: {passed}");
    }
    // What another run shows is not of this one.
    let s = Scratch::new("pm-run");
    let p = began(&s, CHECK, true);
    p.began.passed.store(true, Ordering::Relaxed);
    let _fake = engine_with(&s, &its("running", 9, "starting", Some(OTHER)));
    p.looks_at_ports();
    assert!(mark(&p).opened.is_empty());
}

/// A check that passed says more than the port alone: with another check, that is still to pass.
#[test]
fn a_port_that_was_open_before_any_check_passed_is_not_enough_for_a_new_check() {
    let s = Scratch::new("pm-check");
    let was = awake(&s, "");
    assert!(next(&s, &corrected(&s, &was, CHECK, 5433), None).is_some());
}

/// In what a copy holds nothing says that the first start went on to its end.
#[test]
fn a_restored_copy_does_not_have_the_ports() {
    let s = Scratch::new("pm-copy");
    let p = awake(&s, CHECK);
    let copies = p.first.of_copies(&[("data", "shop-db-data")]);
    p.first
        .restored(&[("data", "shop-db-data", "v1")], &copies)
        .unwrap();
    assert!(matches!(mark(&p).came, Came::Half(_)));
    assert!(next(&s, &corrected(&s, &p, CHECK, 5433), None).is_some());
}

#[test]
fn it_is_said_which_port_listens() {
    let s = Scratch::new("pm-said");
    let p = awake(&s, CHECK);
    let (id, said) = p.first_start_said().unwrap();
    assert_eq!(id, "first_start");
    assert_eq!(
        said,
        "nothing listens on its port 5432 yet; it listens on 5433"
    );
    let _fake = engine_with(&s, &its("running", 5, "ready", Some(&[1, 2, 3, 4, 5433])));
    p.looks_at_ports();
    let (_, said) = p.first_start_said().unwrap();
    assert!(
        said.ends_with("it listens on 1, 2, 3, 4 and others"),
        "{said}"
    );
}

/// Its time is over, and it serves on another port: whole enough to be copied for who names it, but not while it starts.
#[test]
fn one_with_a_wrong_port_can_be_copied() {
    for (ready, does) in [("ready", Copies::Named), ("starting", Copies::Waits)] {
        let s = Scratch::new("pm-backup");
        let p = awake(&s, CHECK);
        let _fake = engine_with(&s, &its("running", 5, ready, Some(OTHER)));
        assert_eq!(p.copies().unwrap().0, does, "{ready}");
    }
}

/// Who needs it is held up while it may be at work, and no longer.
#[test]
fn who_needs_it_waits_while_nothing_listens() {
    let rows = [
        (CHECK, true, Some(&[][..]), true),
        (CHECK, true, Some(OTHER), false),
        (CHECK, true, Some(&[5432][..]), false),
        // Nobody can tell, and it has run for long.
        (CHECK, true, None, false),
        // It sets nothing up.
        (CHECK, false, Some(&[][..]), false),
    ];
    for (plus, scripts, open, waits) in rows {
        let s = Scratch::new("pm-needs");
        let p = began(&s, plus, scripts);
        let _fake = engine_with(&s, &its("running", 5, "ready", open));
        p.is_awake_by_its_check();
        assert_eq!(p.is_at_work().is_some(), waits, "{scripts} {open:?}");
        if waits {
            assert!(p.use_as_it_is(false).unwrap());
            assert_eq!(p.is_at_work(), None, "a person says that it is good");
        }
    }
}

/// The look at one awake by its check ends once its port is open, or another start has begun.
#[test]
fn it_is_looked_at_until_its_port_opens() {
    let s = Scratch::new("pm-watch");
    let p = began(&s, CHECK, true);
    let nth = p.began.nth();
    {
        let _fake = engine_with(&s, &its("running", 5, "ready", Some(&[])));
        p.is_awake_by_its_check();
        assert!(p.waits_on(nth, true));
        assert!(!p.waits_on(nth + 1, true), "that start is over");
    }
    let _fake = engine_with(&s, &its("running", 5, "ready", Some(&[5432])));
    assert!(p.waits_on(nth, false), "no engine is started for it");
    assert!(!p.waits_on(nth, true));
    assert_eq!(p.first_start_said(), None);
    assert!(mark(&p).settled);
}
