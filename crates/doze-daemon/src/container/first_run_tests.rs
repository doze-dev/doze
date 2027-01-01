//! Which run finishes a first start, against the scripted engine: the one that began it, and no other.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::super::reset_tests::*;
use super::super::unfinished::{OUTSIDE, Unfinished};
use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

impl ContainerPlanner {
    /// As once its check alone has passed on a first start, for who tests what others are told of that.
    pub(crate) fn is_shut_on_its_first_start(&self) {
        for is in [&self.began.shut, &self.began.open, &self.began.passed] {
            is.store(true, Ordering::Relaxed);
        }
    }
}

const NAME: &str = "shop-db-data";
/// When the run of the first start began, and another one after it.
const FIRST: u64 = 5;
const LATER: u64 = 9;

/// db's container in `phase`, its run begun at `at`, its probe in `ready`.
fn its(phase: &str, at: u64, ready: Option<&str>) -> Value {
    let mut v = made(OURS, "shop-db", &ours());
    let c = v["ok"]["container"].as_object_mut().unwrap();
    c.insert("id".into(), "c1".into());
    c.insert("phase".into(), phase.into());
    if at > 0 {
        c.insert("started_ms".into(), at.into());
    }
    if let Some(state) = ready {
        let ready = json!({"state": state, "probe": "port 5432", "within_ms": 1000});
        c.insert("ready".into(), ready);
    }
    v
}

fn engine_with(s: &Scratch, container: &Value) -> FakeEngine {
    let labels =
        json!({"dev.doze.stack": "shop", "dev.doze.block": "db", super::super::VOLUME_LABEL: "v1"});
    start(
        &s.0,
        &[
            always("container.inspect", container),
            always("volume.list", &volumes(&[volume(NAME, labels, &[OURS])])),
        ],
    )
}

/// db, of an image that sets itself up, and its first start begun by a daemon; its run is not known yet.
fn begins(s: &Scratch) -> Arc<ContainerPlanner> {
    let eyes = super::super::look_into::Eyes {
        declares: |_, _| Ok(vec!["/var/lib/postgresql/data".into()]),
        serves: |_, _| Default::default(),
        has: |_, _, _| true,
        written: |_, _, all| Ok(vec![true; all.len()]),
    };
    let p = Arc::new(ContainerPlanner {
        eyes,
        ..ContainerPlanner::clone(&planner(&s.0, DB))
    });
    let made = BTreeMap::from([(NAME.to_owned(), "v1".to_owned())]);
    p.first.begin(&p.want, &made).unwrap();
    let _fake = engine_with(s, &its("created", 0, None));
    p.first_begins().unwrap();
    assert!(p.began.is_here() && p.is_open());
    p
}

/// The same, once it runs.
fn began(s: &Scratch) -> Arc<ContainerPlanner> {
    let p = begins(s);
    let _fake = engine_with(s, &its("running", FIRST, Some("starting")));
    p.notes_run(&AtomicBool::new(false), Instant::now() + LEFT_WAITS);
    assert_eq!(mark(&p).run, format!("c1/{FIRST}"));
    assert!(!p.began.is_here());
    p
}

fn mark(p: &ContainerPlanner) -> Mark {
    p.first.marks(&[NAME.to_owned()]).remove(0)
}

/// The next start of `p`, whose container sleeps after the run that began at `at`.
fn next(s: &Scratch, p: &ContainerPlanner, at: u64) -> Option<Unfinished> {
    let _fake = engine_with(s, &its("asleep", at, None));
    p.unfinished()
}

#[test]
fn the_run_that_began_it_finishes_it() {
    let s = Scratch::new("fr-own");
    let p = began(&s);
    let _fake = engine_with(&s, &its("running", FIRST, Some("ready")));
    p.is_ready_now();
    assert!(mark(&p).settled);
}

/// Put to sleep in it, a connection does not wake it, and every look at the project says so.
#[tokio::test]
async fn one_that_sleeps_in_its_first_start_is_said_to_be_cut_off() {
    use super::super::truth::{Heard, Seen};
    let s = Scratch::new("fr-asleep");
    let p = began(&s);
    let service = doze_engine::Service::planned("db", p.clone());
    let e = doze_engine::Engine::builder("shop", s.0.join("stack"));
    let e = e.home(s.0.clone()).service(service).build().unwrap();
    let cut = |seen| {
        p.heard(Heard::from(seen));
        let (labels, around) = (BTreeMap::new(), crate::view::Around::default());
        crate::view::snapshot(&e, &labels, std::slice::from_ref(&p), &around)[0].first_start_cut
    };
    assert!(!cut(Seen::Starting), "it runs");
    assert!(cut(Seen::Asleep) && cut(Seen::Stopped));
    // One that finished wakes on a connection.
    let _fake = engine_with(&s, &its("running", FIRST, Some("ready")));
    p.is_ready_now();
    assert!(!cut(Seen::Asleep));
}

/// `docker start` on what was cut off: ready at once, with a part of the scripts.
#[test]
fn another_run_that_is_ready_does_not() {
    let s = Scratch::new("fr-other");
    let p = began(&s);
    {
        let _fake = engine_with(&s, &its("running", LATER, Some("ready")));
        p.first_begins().unwrap();
        p.is_ready_now();
        p.answered();
    }
    assert!(!mark(&p).settled);
    let it = next(&s, &p, LATER).unwrap();
    // Nor is it surely half made: somebody may have used it so.
    assert!(it.happened().ends_with(OUTSIDE), "{it:?}");
    assert!(it.there().contains("may be whole"), "{it:?}");
}

/// The engine says nothing at the moment that it is ready: a whole one is not called half made for that.
#[test]
fn one_that_this_daemon_began_and_waited_for_is_finished_by_it() {
    let s = Scratch::new("fr-here");
    let p = begins(&s);
    p.is_ready_now();
    assert!(mark(&p).settled);
}

/// The wrong `ready`: whole, late for ever, and a client writes to it.
#[test]
fn a_client_that_is_answered_finishes_a_late_one() {
    let s = Scratch::new("fr-client");
    let p = began(&s);
    p.is_late();
    {
        let _fake = engine_with(&s, &its("running", FIRST, Some("not-ready")));
        p.answered();
    }
    assert!(mark(&p).settled && !p.is_open());
    assert_eq!(next(&s, &p, FIRST), None);
    p.is_ready_now();
}

#[test]
fn an_answer_that_could_not_be_noted_is_noted_with_the_next() {
    let s = Scratch::new("fr-again");
    let p = began(&s);
    p.answered();
    assert!(p.is_open() && !mark(&p).settled, "no engine answers here");
    let _fake = engine_with(&s, &its("running", FIRST, Some("not-ready")));
    p.answered();
    assert!(mark(&p).settled);
}

#[test]
fn a_late_one_nobody_used_may_be_whole() {
    let s = Scratch::new("fr-late");
    let p = began(&s);
    p.is_late();
    let it = next(&s, &p, FIRST).unwrap();
    assert!(it.happened().ends_with(LATE), "{it:?}");
    assert!(it.there().contains("may be whole"), "{it:?}");
    // And one that was cut in its time may be only partly set up.
    let s = Scratch::new("fr-cut");
    let it = next(&s, &began(&s), FIRST).unwrap();
    assert!(it.there().contains("may be only partly set up"), "{it:?}");
}

/// A daemon was killed during it. What the next one finds, and whether it is finished then.
#[test]
fn one_that_a_killed_daemon_left_is_finished_when_that_is_sure() {
    let zero = Duration::ZERO;
    for (tag, phase, at, ready, finished, whole) in [
        ("ready", "running", FIRST, Some("ready"), true, true),
        // The engine said so just before it was stopped: that is no guess.
        ("at work", "running", FIRST, Some("starting"), false, false),
        ("late", "running", FIRST, Some("not-ready"), false, true),
        ("an old engine", "running", FIRST, None, false, true),
        ("another run", "running", LATER, Some("ready"), false, true),
        ("ended", "exited", FIRST, None, false, true),
        ("asleep", "asleep", FIRST, None, false, true),
    ] {
        let s = Scratch::new("fr-left");
        let p = began(&s);
        {
            let _fake = engine_with(&s, &its(phase, at, ready));
            p.watched_again(zero, &|| false, &mut |_| ());
        }
        assert_eq!(mark(&p).settled, finished, "{tag}");
        let it = next(&s, &p, at);
        assert_eq!(it.is_none(), finished, "{tag}");
        assert!(!p.is_unfinished(), "{tag}");
        let Some(it) = it else {
            continue;
        };
        let why = it.refusal();
        assert_eq!(why.contains("may be whole"), whole, "{tag}: {why}");
        let at = |what: &str| why.find(what).unwrap_or_else(|| panic!("{what}: {why}"));
        assert!(
            at("doze backup db") < at("doze up --as-is db"),
            "{tag}: {why}"
        );
        assert!(
            at("doze up --as-is db") < at("doze reset db"),
            "{tag}: {why}"
        );
    }
}

/// The next daemon takes up what it would not have to make again, and only what is at work in its first start.
#[test]
fn one_at_work_goes_on_as_it_is() {
    // (what it is, its phase, when its run began, its check, what the daemon that was killed noted, same block, it goes on)
    for (tag, phase, at, ready, noted, same, goes_on) in [
        ("at work", "running", FIRST, "starting", "", true, true),
        ("late", "running", FIRST, "not-ready", LATE, true, true),
        ("finished", "running", FIRST, "ready", "", true, false),
        ("another run", "running", LATER, "starting", "", true, false),
        ("it sleeps", "asleep", FIRST, "starting", "", true, false),
        (
            "another block",
            "running",
            FIRST,
            "starting",
            "",
            false,
            false,
        ),
    ] {
        let s = Scratch::new("fr-goes-on");
        let p = began(&s);
        assert!(!p.goes_on(), "no engine runs");
        if !noted.is_empty() {
            p.may_be_missed(noted);
        }
        let spec = p.want.fingerprint();
        let spec = if same { &*spec } else { "other" };
        let mut v = its(phase, at, Some(ready));
        v["ok"]["container"]["request"]["labels"][super::super::SPEC_LABEL] = spec.into();
        let _fake = engine_with(&s, &v);
        assert_eq!(p.goes_on(), goes_on, "{tag}");
    }
}

/// Stopped at once it would leave a part of a set-up.
#[test]
fn one_at_work_has_time_to_finish_and_that_is_said() {
    let s = Scratch::new("fr-waits");
    let p = began(&s);
    let at_work = on(
        "container.inspect",
        &its("running", FIRST, Some("starting")),
    );
    let ready = always("container.inspect", &its("running", FIRST, Some("ready")));
    let none = always("volume.list", &volumes(&[]));
    let _fake = start(&s.0, &[at_work.clone(), at_work, ready, none]);
    let mut said = Vec::new();
    p.watched_again(LEFT_WAITS, &|| false, &mut |l| said.push(l));
    assert!(mark(&p).settled);
    assert_eq!(said.len(), 1, "{said:?}");
}

/// `doze down` while the next daemon waits for it: that one does not keep a person waiting.
#[test]
fn a_stop_ends_the_wait() {
    let s = Scratch::new("fr-over");
    let p = began(&s);
    let _fake = engine_with(&s, &its("running", FIRST, Some("starting")));
    let begun = Instant::now();
    let asked = || begun.elapsed() > LOOKS * 2;
    p.watched_again(LEFT_WAITS, &asked, &mut |_| ());
    assert!(begun.elapsed() < LEFT_WAITS / 4);
    assert_eq!(mark(&p).missed, "", "it is at work, and that is known");
    assert!(p.is_unfinished());
}

/// Who started this daemon takes ten seconds without a word for its end.
#[test]
fn the_wait_is_said_again_and_again() {
    let s = Scratch::new("fr-again-said");
    let p = began(&s);
    let _fake = engine_with(&s, &its("running", FIRST, Some("starting")));
    let mut said = Vec::new();
    let within = SAY_EVERY + LOOKS * 4;
    p.watched_again(within, &|| false, &mut |l| said.push(l));
    assert_eq!(said.len(), 2, "{said:?}");
}
