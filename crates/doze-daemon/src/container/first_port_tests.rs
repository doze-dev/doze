//! A first start and its port, against the scripted engine: what finishes it, what keeps it from an idle sleep, and what the
//! next start makes of it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::super::first_run::run_of;
use super::super::look_into::Eyes;
use super::super::reset_tests::*;
use super::super::truth::{Heard, Seen};
use super::super::truth_run::hear;
use super::super::unfinished::{Copies, Unfinished};
use super::super::{VOLUME_LABEL, engine};
use super::*;
use doze_containers_client::fake::FakeEngine;
use doze_engine::rest::Rest;
use doze_volume_copy::as_made::Serves;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

const NAME: &str = "shop-db-data";
pub(in super::super) const BLOCK: &str = "container \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n  PLUS\n  volume \"data\" { path = \"/var/lib/postgresql/data\" }\n}\n";
pub(in super::super) const CHECK: &str = "ready = exec(\"pg_isready -U app\")";
const PORT: &[u16] = &[5432];

/// db's container in `phase`, its run begun at `at`, its probe in `ready`, listening on `open`.
pub(in super::super) fn its(phase: &str, at: u64, ready: &str, open: Option<&[u16]>) -> Value {
    let mut v = made(OURS, "shop-db", &ours());
    let c = v["ok"]["container"].as_object_mut().unwrap();
    c.insert("id".into(), "c1".into());
    c.insert("phase".into(), phase.into());
    if at > 0 {
        c.insert("started_ms".into(), at.into());
    }
    if let Some(open) = open {
        c.insert("listening".into(), json!(open));
    }
    if phase == "running" {
        let ready = json!({"state": ready, "probe": "exec x", "within_ms": 1000});
        c.insert("ready".into(), ready);
    }
    v
}

pub(in super::super) fn engine_with(s: &Scratch, container: &Value) -> FakeEngine {
    let labels = json!({"dev.doze.stack": "shop", "dev.doze.block": "db", VOLUME_LABEL: "v1"});
    start(
        &s.0,
        &[
            always("container.inspect", container),
            always("volume.list", &volumes(&[volume(NAME, labels, &[OURS])])),
            always("container.ready", container),
            always("container.sleep", container),
        ],
    )
}

/// db with `plus` in its block, of an image that sets itself up (`scripts`) or not, its first start begun in the run at 5.
pub(in super::super) fn began(s: &Scratch, plus: &str, scripts: bool) -> Arc<ContainerPlanner> {
    let block = BLOCK.replace("PLUS", plus);
    began_at(s, &block, (scripts, |_, _| serves(&[5432])), 5)
}

/// What an image says that it runs.
pub(in super::super) type Image = fn(&doze_volume_copy::Engine, &[String]) -> Serves;

/// One that runs `postgres`, and serves on `ports`.
pub(in super::super) fn serves(ports: &[u16]) -> Serves {
    Serves {
        ports: ports.to_vec(),
        entrypoint: vec!["docker-entrypoint.sh".into()],
        program: "postgres".into(),
    }
}

/// The same of any `block`, of an image with these ports, in the run at `at`.
pub(in super::super) fn began_at(
    s: &Scratch,
    block: &str,
    (scripts, serves): (bool, Image),
    at: u64,
) -> Arc<ContainerPlanner> {
    let eyes = Eyes {
        declares: |_, _| Ok(vec!["/var/lib/postgresql/data".into()]),
        serves,
        has: if scripts {
            |_, _, _| true
        } else {
            |_, _, _| false
        },
        written: |_, _, all| Ok(vec![true; all.len()]),
    };
    let p = Arc::new(ContainerPlanner {
        eyes,
        ..ContainerPlanner::clone(&planner(&s.0, block))
    });
    let made = BTreeMap::from([(NAME.to_owned(), "v1".to_owned())]);
    p.first.begin(&p.want, &made).unwrap();
    {
        let _fake = engine_with(s, &its("created", 0, "", None));
        p.first_begins().unwrap();
    }
    {
        let _fake = engine_with(s, &its("running", at, "starting", Some(&[])));
        p.notes_run(&AtomicBool::new(false), Instant::now() + LOOKS);
    }
    p
}

pub(in super::super) fn mark(p: &ContainerPlanner) -> Mark {
    p.first.marks(&[NAME.to_owned()]).remove(0)
}

/// The next start, on a container that sleeps after `it`.
pub(in super::super) fn next(
    s: &Scratch,
    p: &ContainerPlanner,
    open: Option<&[u16]>,
) -> Option<Unfinished> {
    let _fake = engine_with(s, &its("asleep", 5, "", open));
    p.unfinished()
}

#[test]
fn the_port_is_waited_for_where_a_check_could_pass_without_it() {
    let rows = [
        (CHECK, Some(5432)),
        ("ready = log(\"ready to accept\")", Some(5432)),
        ("ready = http(\"/up\")", Some(5432)),
        // The engine looks at the port itself.
        ("", None),
        ("ready = tcp()", None),
        // The main one decides.
        (
            "ready = exec(\"true\")\n  port \"web\" { port = 80 }",
            Some(5432),
        ),
    ];
    for (plus, port) in rows {
        let s = Scratch::new("fp-which");
        assert_eq!(began(&s, plus, true).waits_for_port(), port, "{plus}");
        // And of an image that has no scripts, for its container never ran.
        let s = Scratch::new("fp-which-own");
        assert_eq!(began(&s, plus, false).waits_for_port(), port, "{plus}");
    }
    // Nobody can tell of UDP: a port of its image shows it, and only of one that sets itself up.
    for (scripts, port) in [(true, Some(5432)), (false, None)] {
        let s = Scratch::new("fp-udp");
        let p = began(&s, "protocol = \"udp\"\n  ready = exec(\"true\")", scripts);
        assert_eq!(p.waits_for_port(), port);
    }
    // Once it is finished, a later start goes by its check.
    let s = Scratch::new("fp-later");
    let p = began(&s, CHECK, true);
    let _fake = engine_with(&s, &its("running", 5, "ready", Some(PORT)));
    p.is_ready_now();
    p.first_begins().unwrap();
    assert!(mark(&p).settled);
    assert_eq!(p.waits_for_port(), None);
}

/// Awake by its check alone: not finished by that, until its port is open in the same run. An idle rule passes it by.
#[test]
fn one_awake_by_its_check_is_finished_when_its_port_opens() {
    let s = Scratch::new("fp-shut");
    let p = began(&s, CHECK, true);
    {
        let _fake = engine_with(&s, &its("running", 5, "ready", Some(&[])));
        p.is_awake_by_its_check();
        assert!(!mark(&p).settled);
        assert!(p.first_start_runs().is_some(), "it is not put to sleep");
        assert!(p.first_start_said().unwrap().1.contains("5432"));
    }
    {
        // Another run says nothing of this one.
        let _fake = engine_with(&s, &its("running", 9, "ready", Some(PORT)));
        assert!(p.first_start_runs().is_some());
    }
    let _fake = engine_with(&s, &its("running", 5, "ready", Some(PORT)));
    assert_eq!(p.first_start_runs(), None);
    assert!(mark(&p).settled);
    assert_eq!(p.first_start_said(), None);
}

/// The whole wait: its check passes, its port stays shut for its time, its check passes still. Awake, and not finished.
#[tokio::test]
async fn a_wait_that_its_check_ends_alone_does_not_finish_it() {
    use doze_engine::ready::Readiness;
    let s = Scratch::new("fp-wait");
    let p = began(&s, CHECK, true);
    let passes = its("running", 5, "ready", Some(&[]));
    let labels = json!({"dev.doze.stack": "shop", "dev.doze.block": "db", VOLUME_LABEL: "v1"});
    let _fake = start(
        &s.0,
        &[
            on("container.ready", &passes),
            on(
                "container.ready",
                &its("running", 5, "not-ready", Some(&[])),
            ),
            always("container.ready", &passes),
            always("container.inspect", &passes),
            always("volume.list", &volumes(&[volume(NAME, labels, &[OURS])])),
        ],
    );
    assert!(p.wait().await.is_ok());
    assert!(!mark(&p).settled);
    assert_eq!(mark(&p).missed, SHUT);
}

/// Stopped at once, and whole all the same: a set-up that takes a second is over before a stop's ten are. The engine calls it
/// asleep from the beginning of the stop, and says at the end which ports listened: where the port is the check, it passed.
#[test]
fn one_whose_check_is_its_port_is_finished_with_that() {
    for (plus, open, refused) in [
        ("", Some(PORT), false),
        ("ready = tcp()", Some(PORT), false),
        ("", Some(&[][..]), true),
        ("", None, true),
        // Nobody asked its check.
        (CHECK, Some(PORT), true),
    ] {
        let s = Scratch::new("fp-stopped");
        let p = began(&s, plus, true);
        assert_eq!(next(&s, &p, open).is_some(), refused, "{plus} {open:?}");
        assert_eq!(mark(&p).settled, !refused, "{plus} {open:?}");
    }
}

/// What waited for an earlier start ends late, and takes nothing from the one that has begun since.
#[test]
fn the_end_of_an_earlier_wait_leaves_the_next_start_alone() {
    let s = Scratch::new("fp-nth");
    let p = began(&s, CHECK, true);
    let nth = p.began.nth();
    p.is_copied();
    p.began.resumes.store(true, Ordering::Relaxed);
    let _fake = engine_with(&s, &its("asleep", 5, "", Some(PORT)));
    p.first_begins().unwrap();
    p.began.is_over(nth);
    assert!(p.began.is_here(), "its run is still to be noted");
    p.began.is_over(p.began.nth());
    assert!(!p.began.is_here());
}

/// It ended between the look before a start and the start: what it left is looked into, and not begun on again.
#[test]
fn one_that_ended_just_before_its_start_is_looked_into() {
    let s = Scratch::new("fp-between");
    let p = began(&s, CHECK, true);
    {
        let _fake = engine_with(&s, &its("running", 5, "starting", Some(&[])));
        assert_eq!(p.unfinished(), None, "it is at work");
    }
    let _fake = engine_with(&s, &its("asleep", 5, "", Some(&[])));
    let why = p.first_begins().unwrap_err();
    assert!(super::super::unfinished::is_refusal(&why), "{why}");
}

/// Stopped before anybody looked: the engine keeps which ports were open.
#[test]
fn what_its_next_start_makes_of_one_awake_by_its_check() {
    for (open, refused) in [(Some(PORT), false), (Some(&[][..]), true)] {
        let s = Scratch::new("fp-next");
        let p = began(&s, CHECK, true);
        {
            let _fake = engine_with(&s, &its("running", 5, "ready", Some(&[])));
            p.is_awake_by_its_check();
        }
        let it = next(&s, &p, open);
        assert_eq!(it.is_some(), refused, "{it:?}");
        if let Some(it) = it {
            assert!(it.there().contains("may be whole"), "{it:?}");
            // It may be half made: the copy first, then where to look, and nothing that deletes before the end.
            let ways = it.ways();
            let at = |what: &str| ways.find(what).unwrap_or_else(|| panic!("{what}: {ways}"));
            assert!(ways.starts_with("`doze backup db` keeps a copy"), "{ways}");
            assert!(at("doze logs db") < at("--as-is") && at("--as-is") < at("doze reset"));
        }
        assert_eq!(mark(&p).settled, !refused);
    }
}

/// Awake, and a person says that it is good: noted at once, nothing is said of it any more, and it may sleep.
#[test]
fn as_it_is_finishes_one_that_is_awake() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    for (ready, open) in [("ready", Some(&[][..])), ("not-ready", Some(PORT))] {
        let s = Scratch::new("fp-asis");
        let p = began(&s, CHECK, true);
        let fake = engine_with(&s, &its("running", 5, ready, open));
        match ready {
            "ready" => p.is_awake_by_its_check(),
            _ => p.is_late(),
        }
        let why = p.use_as_it_is(true).unwrap_err();
        assert!(why.contains("is under way"), "{why}");
        assert!(rt.block_on(p.rest()).is_some(), "nothing changed");
        assert!(p.use_as_it_is(false).unwrap(), "{ready}");
        assert_eq!(p.first_start_said(), None, "{ready}");
        assert_eq!(p.copies().unwrap().0, Copies::AsAny, "{ready}");
        assert!(rt.block_on(p.rest()).is_none(), "{ready}: it may sleep");
        assert!(!p.use_as_it_is(false).unwrap(), "said once");
        drop(fake);
        assert_eq!(next(&s, &p, Some(&[])), None, "{ready}");
    }
}

/// An image that sets nothing up once is never asked about, but its first start is not cut by an idle rule either.
#[test]
fn another_image_awake_by_its_check_stays_awake_and_starts_again() {
    let s = Scratch::new("fp-own");
    let p = began(&s, CHECK, false);
    {
        let _fake = engine_with(&s, &its("running", 5, "ready", Some(&[])));
        p.is_awake_by_its_check();
        assert!(p.first_start_runs().is_some());
    }
    assert_eq!(next(&s, &p, Some(&[])), None);
}

/// Late, at work or quiet, its check never passes or it was started by somebody else: no idle rule cuts it.
#[test]
fn no_first_start_that_is_not_finished_is_put_to_sleep_for_being_idle() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    for (plus, at, ready, open) in [
        ("", 5, "not-ready", Some(&[][..])),
        ("", 5, "starting", None),
        (CHECK, 5, "ready", Some(&[])),
        (CHECK, 5, "not-ready", Some(PORT)),
        (CHECK, 9, "ready", Some(PORT)),
    ] {
        let s = Scratch::new("fp-idle");
        let p = began(&s, plus, true);
        let fake = engine_with(&s, &its("running", at, ready, open));
        let used = rt.block_on(p.rest());
        assert!(used.is_some(), "{plus} {at} {ready}");
        assert!(!fake.ops().iter().any(|o| o == "container.sleep"));
        // A person says that it is good, and it sleeps as any other.
        p.first
            .came(&[NAME.to_owned()], |_| {
                super::super::unfinished::Came::AsItIs
            })
            .unwrap();
        p.is_ready_now();
        assert!(rt.block_on(p.rest()).is_none(), "{plus} {at} {ready}");
        assert!(fake.ops().iter().any(|o| o == "container.sleep"));
    }
}

/// A wrong check, data in it, stopped before its time was over: it is told as one that may be whole, and so is one of which
/// the port was seen open while it was waited for.
#[test]
fn one_whose_port_was_open_may_be_whole() {
    let s = Scratch::new("fp-wrong");
    let it = next(&s, &began(&s, CHECK, true), Some(PORT)).unwrap();
    let why = it.refusal();
    assert!(why.contains("may be whole"), "{why}");
    assert!(why.contains("`ready` line does not change this"), "{why}");
    let at = |what: &str| why.find(what).unwrap_or_else(|| panic!("{what}: {why}"));
    assert!(at("--as-is") < at("doze reset"), "{why}");
    assert!(at("doze backup") < at("--as-is"), "{why}");
    let s = Scratch::new("fp-seen");
    let p = began(&s, CHECK, true);
    p.may_be_missed(OPEN);
    p.may_be_missed(super::super::unfinished::LATE);
    let it = next(&s, &p, None).unwrap();
    assert!(it.happened().ends_with(OPEN), "{it:?}");
}

/// A killed daemon left it, its check passes and its port is shut: the server that runs its scripts may be the one that answers.
#[test]
fn one_left_with_its_port_shut_is_not_called_finished() {
    let s = Scratch::new("fp-left");
    let p = began(&s, CHECK, true);
    {
        let _fake = engine_with(&s, &its("running", 5, "ready", Some(&[])));
        p.left_alone(Duration::ZERO, &|| false, &mut |_| ());
    }
    assert_eq!(mark(&p).missed, SHUT);
    let why = next(&s, &p, Some(&[])).unwrap().refusal();
    assert!(why.contains("or only partly set up"), "{why}");
}

/// What a backup makes of one that runs and is not known to be finished.
#[test]
fn one_that_may_be_whole_is_copied_while_it_runs() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    for (ready, open, does) in [
        ("starting", Some(PORT), Copies::Waits),
        ("not-ready", Some(&[][..]), Copies::Waits),
        ("ready", Some(&[]), Copies::Waits),
        ("not-ready", Some(PORT), Copies::Named),
        // Nobody can tell: it could be at work.
        ("not-ready", None, Copies::Waits),
    ] {
        let s = Scratch::new("fp-copy");
        let p = began(&s, CHECK, true);
        let fake = engine_with(&s, &its("running", 5, ready, open));
        let (now, said) = p.copies().unwrap();
        assert_eq!(now, does, "{ready} {open:?}");
        assert_eq!(said.is_some(), now == Copies::Named);
        let whole = said.is_some_and(|u| super::super::unfinished::may_be_whole(&u.happened()));
        assert_eq!(whole, now == Copies::Named);
        let held = rt.block_on(crate::hold::sets_up(std::slice::from_ref(&p)));
        assert_eq!(held.is_ok(), now == Copies::Named, "{ready} {open:?}");
        drop(fake);
        // Stopped, it is asked about, but for the start that ends the copy.
        assert!(next(&s, &p, open).is_some());
        p.resumes(true);
        assert_eq!(
            next(&s, &p, open).is_none(),
            now == Copies::Named,
            "{ready} {open:?}"
        );
    }
}

/// The start after a copy is the first start gone on with: its run can finish it, and the one after that is asked about.
#[test]
fn after_a_copy_it_goes_on_as_it_was() {
    let s = Scratch::new("fp-on");
    let p = began(&s, CHECK, true);
    {
        let _fake = engine_with(&s, &its("running", 5, "not-ready", Some(PORT)));
        p.is_copied();
    }
    assert!(next(&s, &p, Some(PORT)).is_some());
    p.resumes(true);
    {
        let _fake = engine_with(&s, &its("asleep", 5, "", Some(PORT)));
        p.first_begins().unwrap();
    }
    assert!(next(&s, &p, Some(PORT)).is_some(), "only that one start");
    let s = Scratch::new("fp-on-used");
    let p = began(&s, CHECK, true);
    {
        let _fake = engine_with(&s, &its("running", 5, "not-ready", Some(PORT)));
        p.is_copied();
    }
    p.resumes(true);
    {
        let _fake = engine_with(&s, &its("asleep", 5, "", Some(PORT)));
        p.first_begins().unwrap();
    }
    let _fake = engine_with(&s, &its("running", 9, "not-ready", Some(PORT)));
    p.notes_run(&AtomicBool::new(false), Instant::now() + LOOKS);
    p.answered();
    assert!(mark(&p).settled, "a client was answered");
}

/// `docker start` on what is half made: it is awake, and that is not all there is to say.
#[test]
fn one_that_runs_half_made_says_so() {
    // Whether or not somebody looked into it meanwhile.
    for looked in [true, false] {
        let s = Scratch::new("fp-half");
        let p = began(&s, "", true);
        if looked {
            assert!(next(&s, &p, Some(&[])).is_some());
        }
        let _fake = engine_with(&s, &its("running", 9, "ready", Some(PORT)));
        p.first_begins().unwrap();
        p.is_ready_now();
        let (_, said) = p.first_start_said().unwrap();
        assert!(said.contains("not seen to finish"), "{said}");
    }
    // One that a new daemon finds at work is the first start itself.
    let s = Scratch::new("fp-same");
    let p = began(&s, "", true);
    let _fake = engine_with(&s, &its("running", 5, "starting", Some(&[])));
    p.first_begins().unwrap();
    assert_eq!(p.first_start_said(), None);
}

/// Late by its check, which passes then on the server that runs the scripts: it stays late, and the engine is asked to say
/// when the port opens.
#[tokio::test]
async fn a_late_one_whose_check_passes_is_late_until_its_port_opens() {
    use doze_engine::ready::{Late, Readiness};
    let s = Scratch::new("fp-late");
    let p = began(&s, CHECK, true);
    let e = doze_engine::Engine::builder("shop", s.0.join("e"))
        .build()
        .unwrap();
    let late = |why: &str| Late {
        why: why.into(),
        setting_up: true,
    };
    p.heard(Heard {
        late: Some(late("not ready in time")),
        ..Heard::from(Seen::Late)
    });
    let known = {
        let fake = engine_with(&s, &its("running", 5, "ready", Some(&[])));
        hear(&e, &p).await;
        let known = p.late_now(Some(late("not ready in time"))).await.unwrap();
        assert_eq!(known.why, "port 5432 does not listen");
        let asked = fake.seen().join("\n");
        assert!(asked.contains(r#""by":{"probe":"port""#), "{asked}");
        known
    };
    assert!(!mark(&p).settled);
    let _fake = engine_with(&s, &its("running", 5, "ready", Some(PORT)));
    hear(&e, &p).await;
    assert_eq!(p.late_now(Some(known)).await, None);
    assert!(mark(&p).settled);
}

/// The word the app asks by: in every state it runs in, and in none where a stop cuts nothing.
#[test]
fn a_first_start_is_said_in_every_state_it_runs_in() {
    use Seen::*;
    let s = Scratch::new("fp-word");
    let p = began(&s, CHECK, true);
    let shut = engine_with(&s, &its("running", 5, "ready", Some(&[])));
    let said = |p: &ContainerPlanner, seen| {
        p.heard(Heard::from(seen));
        p.first_start_word()
    };
    for (seen, word) in [
        (Starting, "at_work"),
        (Late, "at_work"),
        (Unknown, "unfinished"),
        (Gone, ""),
        (Stopped, ""),
        (Halted, ""),
        (Asleep, ""),
    ] {
        assert_eq!(said(&p, seen), word, "{seen:?}");
    }
    // Awake by its check, its port shut; then open, and finished.
    p.is_awake_by_its_check();
    assert_eq!(said(&p, Awake), "at_work");
    drop(shut);
    let _fake = engine_with(&s, &its("running", 5, "ready", Some(PORT)));
    p.first_start_runs();
    for seen in [Awake, Starting, Late] {
        assert_eq!(said(&p, seen), "", "{seen:?}: it is finished");
    }
    // An image that sets nothing up has nothing to cut.
    let p = began(&Scratch::new("fp-word-none"), CHECK, false);
    assert_eq!(said(&p, Starting), "");
}

/// The run of a container that the engine still shows after its start was asked for is the one before.
#[test]
fn the_run_before_is_never_taken_for_the_first_start() {
    // As `sleep`, `off` or `doze restart` leave it, and as `doze containers stop` does; and the same still going down.
    for (phase, shown) in [
        ("asleep", "asleep"),
        ("exited", "exited"),
        ("asleep", "running"),
        ("exited", "running"),
    ] {
        let s = Scratch::new("fp-before");
        let p = began(&s, "", true);
        let p = Arc::new(ContainerPlanner {
            // It was stopped before it wrote anything.
            eyes: Eyes {
                written: |_, _, all| Ok(vec![false; all.len()]),
                ..p.eyes
            },
            ..ContainerPlanner::clone(&p)
        });
        {
            let _fake = engine_with(&s, &its(phase, 5, "", None));
            assert_eq!(p.unfinished(), None);
            p.first_begins().unwrap();
        }
        let old = on("container.inspect", &its(shown, 5, "starting", None));
        let new = its("running", 9, "ready", Some(PORT));
        let labels = json!({"dev.doze.stack": "shop", "dev.doze.block": "db", VOLUME_LABEL: "v1"});
        let _fake = start(
            &s.0,
            &[
                old.clone(),
                old,
                always("container.inspect", &new),
                always("volume.list", &volumes(&[volume(NAME, labels, &[OURS])])),
            ],
        );
        p.notes_run(&AtomicBool::new(false), Instant::now() + LOOKS);
        let v = engine::found(&p.socket, &p.want).unwrap().unwrap();
        assert_eq!(mark(&p).run, run_of(&v), "{phase}, then {shown}");
        p.is_ready_now();
        assert!(mark(&p).settled);
    }
}
