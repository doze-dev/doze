#![allow(clippy::unwrap_used)] // WHY: test code

use super::*;
use doze_control::fixture::{Answer, FixtureDaemon, Script, temp_socket};
use doze_control::{CheckView, Response};

#[test]
fn one_is_waited_for_unless_its_own_block_ends_the_wait() {
    let rows = [
        // at work or asked its new check, its block changed, finished with that block: waited for
        (true, false, false, true),
        (true, false, true, true),
        (true, true, false, true),
        (true, true, true, false),
        (false, false, false, true),
        (false, false, true, true),
        (false, true, false, false),
        (false, true, true, false),
    ];
    for (at_work, changed, finished, waits) in rows {
        assert_eq!(
            is_waited_for(at_work, changed, finished),
            waits,
            "{at_work} {changed} {finished}"
        );
    }
}

fn view(name: &str, state: &str) -> InstanceView {
    InstanceView {
        name: name.into(),
        kind: "container".into(),
        state: state.into(),
        ..InstanceView::default()
    }
}

fn data(name: &str, sets_up: bool, unfinished: &str) -> DataView {
    DataView {
        name: name.into(),
        kind: "container".into(),
        sets_up,
        unfinished: unfinished.into(),
        ..DataView::default()
    }
}

/// One of each: three at work on their first start, and those that are done, asleep, another daemon's, or no container.
fn one_of_each() -> Snapshot {
    let shut = CheckView {
        id: "first_start".into(),
        name: "nothing listens on its port 5432 yet".into(),
        ..CheckView::default()
    };
    Snapshot {
        instances: vec![
            InstanceView {
                checks: vec![shut],
                ..view("db", "idle")
            },
            InstanceView {
                last_error: "late not ready within 60 s\nits last lines".into(),
                ..view("late", "active")
            },
            view("starts", "booting"),
            view("done", "idle"),
            view("asleep", "reaped"),
            InstanceView {
                shared: "pg".into(),
                ..view("shared", "idle")
            },
            InstanceView {
                kind: "app".into(),
                ..view("web", "idle")
            },
        ],
        ..Snapshot::default()
    }
}

/// Only what runs is asked about, and only what is not finished is named, with what it is at.
#[test]
fn a_stop_cuts_those_that_run_and_are_not_finished() {
    let snap = one_of_each();
    let answer = Answer {
        op: "data".into(),
        response: Response {
            ok: true,
            data: vec![
                data("db", true, ""),
                data(
                    "late",
                    false,
                    "the first start of late was not seen to finish: x",
                ),
                data("starts", true, ""),
                data("done", false, ""),
            ],
            ..Response::default()
        },
        ..Answer::default()
    };
    let daemon = FixtureDaemon::start(
        &temp_socket("first-start"),
        Script {
            answers: vec![answer],
            ..Script::default()
        },
    )
    .unwrap();
    let conn = daemon.client().dial().unwrap();
    let cut = cut_by_a_stop(&conn, &snap);
    let said: Vec<(&str, &str)> = cut.iter().map(|c| (&*c.name, &*c.why)).collect();
    assert_eq!(
        said,
        [
            ("db", "nothing listens on its port 5432 yet"),
            ("late", "late not ready within 60 s"),
            ("starts", "it is not ready yet"),
        ]
    );
    let asked = daemon.requests();
    let asked = asked.iter().find(|r| r.op == "data").unwrap();
    assert_eq!(asked.names, ["db", "late", "starts", "done"]);
}

/// The daemon would say of each that it sets itself up: one that sleeps, or is another daemon's, is not cut here.
#[test]
fn a_stop_of_one_cuts_only_what_runs_here() {
    let snap = Snapshot {
        instances: vec![
            view("db", "idle"),
            view("asleep", "reaped"),
            InstanceView {
                shared: "pg".into(),
                ..view("shared", "idle")
            },
        ],
        ..Snapshot::default()
    };
    let all = ["db", "asleep", "shared"].map(|name| data(name, true, ""));
    let answer = Answer {
        op: "data".into(),
        response: Response {
            ok: true,
            data: all.to_vec(),
            ..Response::default()
        },
        ..Answer::default()
    };
    let script = Script {
        answers: vec![answer],
        ..Script::default()
    };
    let daemon = FixtureDaemon::start(&temp_socket("first-start-one"), script).unwrap();
    let conn = daemon.client().dial().unwrap();
    for (name, is_cut) in [("db", true), ("asleep", false), ("shared", false)] {
        assert_eq!(is_cut_by_a_stop(&conn, &snap, name), is_cut, "{name}");
    }
}

/// What the daemon says of one whose block changed, and why it is waited for then.
#[test]
fn a_changed_block_is_asked_of_the_one_that_runs() {
    use doze_control::judged::{ANOTHER, FINISHED, NOT_YET};
    let said = |result: &str, lines: &[&str]| Response {
        ok: true,
        result: result.into(),
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        ..Response::default()
    };
    let refused = |error: &str| Response {
        error: error.into(),
        ..Response::default()
    };
    for (n, (response, waits)) in [
        (
            said(NOT_YET, &["its port is shut"]),
            Some("its port is shut"),
        ),
        (said(FINISHED, &[]), None),
        (said(ANOTHER, &[]), None),
        (
            refused("the engine says nothing"),
            Some("the engine says nothing"),
        ),
        (refused("unknown op: judge"), None),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = Answer {
            op: "judge".into(),
            instance: "db".into(),
            response,
            ..Answer::default()
        };
        let script = Script {
            answers: vec![answer],
            ..Script::default()
        };
        let socket = temp_socket(&format!("judge-{n}"));
        let daemon = FixtureDaemon::start(&socket, script).unwrap();
        let conn = daemon.client().dial().unwrap();
        assert_eq!(judged(&conn, "db").as_deref(), waits, "{n}");
    }
    let first = First {
        name: "db".into(),
        at_work: false,
        not_yet: Some("its port is shut".into()),
    };
    let why = &words(vec![first], &Snapshot::default())[0].why;
    assert!(why.ends_with("not ready yet: its port is shut"), "{why}");
}

#[test]
fn it_says_what_it_waits_for_and_each_way_on() {
    let all = [Cut {
        name: "db".into(),
        why: "nothing listens on its port 5432 yet".into(),
    }];
    let said = first_said("cache is new in doze.hcl", &all).join("\n");
    for it in [
        "cache is new in doze.hcl",
        "the first start of db",
        "nothing listens on its port 5432 yet",
        "Ctrl-C leaves everything as it is",
        "doze up --as-is db",
        "doze sleep db",
        "doze down --now",
    ] {
        assert!(said.contains(it), "{it}: {said}");
    }
    assert_eq!(
        said_again(&all, Duration::from_secs(20)),
        "still waiting for the first start of db (nothing listens on its port 5432 yet) · 20s so far"
    );
}
