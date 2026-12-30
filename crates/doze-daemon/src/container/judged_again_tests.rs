//! A corrected block, asked of the first start that runs, against the scripted engine. It was begun with a check that never
//! passes, in the run at 5.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::super::first_port::tests::{BLOCK, CHECK, began, engine_with, its, mark};
use super::super::reset_tests::*;
use super::*;
use serde_json::Value;
use std::sync::Arc;

const WRONG: &str = "ready = exec(\"pg_isready -U nobody\")";
const PORT: &[u16] = &[5432];

/// The block as it is now, over the same state folder.
fn now(s: &Scratch, plus: &str, port: u16) -> Arc<ContainerPlanner> {
    let block = BLOCK.replace("PLUS", plus);
    planner(&s.0, &block.replace("5432", &port.to_string()))
}

/// What a first start is that the engine has as `there`, by the block with `plus` and `port`; and whether it is noted as finished.
fn asked(tag: &str, there: &Value, (plus, port): (&str, u16)) -> (JudgedAgain, bool, Vec<String>) {
    let s = Scratch::new(tag);
    let p = began(&s, WRONG, true);
    p.may_be_missed(super::super::unfinished::LATE);
    let fake = engine_with(&s, there);
    let said = p.judged_again(&now(&s, plus, port)).unwrap();
    let asks = fake.seen().into_iter();
    let asks = asks.filter(|l| l.contains("container.ready")).collect();
    (said, mark(&p).settled, asks)
}

#[test]
fn a_corrected_check_is_asked_of_the_run_that_is_there() {
    let shut = "nothing listens on its port 5432 for others yet";
    let longer = format!("{WRONG}\n  ready_timeout = \"9m\"");
    let of = |ready, open| its("running", 5, ready, open);
    for (row, there, block, want) in [
        ("it passes", of("ready", Some(PORT)), (CHECK, 5432), Ok(())),
        (
            "the port alone",
            of("not-ready", Some(PORT)),
            ("", 5432),
            Ok(()),
        ),
        (
            "and is shut",
            of("not-ready", Some(&[][..])),
            ("", 5432),
            Err(shut),
        ),
        // The server that runs the scripts of a first start answers the check too.
        (
            "its port is shut",
            of("ready", Some(&[])),
            (CHECK, 5432),
            Err(shut),
        ),
        (
            "it does not pass",
            of("not-ready", Some(PORT)),
            (CHECK, 5432),
            Err("has not passed yet"),
        ),
        (
            "it is asked",
            of("starting", Some(PORT)),
            (CHECK, 5432),
            Err("has not passed yet"),
        ),
        (
            "more time",
            of("starting", Some(PORT)),
            (&longer, 5432),
            Err("has not passed yet"),
        ),
        (
            "the port, corrected",
            of("ready", Some(&[5433])),
            (WRONG, 5433),
            Ok(()),
        ),
        ("an old engine", of("ready", None), (CHECK, 5432), Ok(())),
    ] {
        let (said, settled, _) = asked("ja-same", &there, block);
        assert_eq!(settled, want.is_ok(), "{row}");
        match (said, want) {
            (JudgedAgain::Finished, Ok(())) => {}
            (JudgedAgain::NotYet(why), Err(what)) => assert!(why.contains(what), "{row}: {why}"),
            (said, _) => panic!("{row}: {said:?}"),
        }
    }
}

/// What another container would be, or another run, is not asked anything.
#[test]
fn only_what_the_block_still_makes_is_asked() {
    let ready = |phase, at| its(phase, at, "ready", Some(PORT));
    let env = format!("{CHECK}\n  env = {{ A = \"b\" }}");
    for (row, there, plus) in [
        ("another variable", ready("running", 5), env.as_str()),
        ("another run", ready("running", 9), CHECK),
        ("it sleeps", ready("asleep", 5), CHECK),
    ] {
        let (said, settled, asks) = asked("ja-other", &there, (plus, 5432));
        assert_eq!(said, JudgedAgain::Another, "{row}");
        assert!(!settled && asks.is_empty(), "{row}: {asks:?}");
    }
}

/// The port is all that the block asks for, and the engine does not say what is open: that proves nothing.
#[test]
fn an_unknown_port_finishes_nothing() {
    let there = its("running", 5, "ready", None);
    let (said, settled, _) = asked("ja-unknown", &there, ("", 5432));
    assert_eq!(said, JudgedAgain::Another);
    assert!(!settled);
}

/// A password can be in a command.
#[test]
fn what_the_check_runs_is_not_repeated() {
    let mut late = its("running", 5, "not-ready", Some(PORT));
    let why = "not ready within 1 s: `/bin/sh -c PGPASSWORD=hunter2 psql` exited with 2";
    late["ok"]["container"]["ready"]["why"] = why.into();
    let check = "ready = exec(\"PGPASSWORD=hunter2 psql\")";
    let (said, ..) = asked("ja-secret", &late, (check, 5432));
    let JudgedAgain::NotYet(why) = said else {
        panic!("{said:?}");
    };
    assert!(
        why.contains("not ready within 1 s") && !why.contains("hunter2"),
        "{why}"
    );
}
