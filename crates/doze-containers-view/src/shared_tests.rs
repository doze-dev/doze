//! Every sentence about an act on a shared container.
#![allow(clippy::unwrap_used)]

use super::*;

fn c(projects: &[&str], connections: u64) -> SharedContainer {
    SharedContainer {
        name: "postgres-18".into(),
        projects: projects.iter().map(|p| (*p).to_owned()).collect(),
        connections,
        asleep: false,
        trouble: String::new(),
        unwritten: Vec::new(),
        gone: Vec::new(),
    }
}

#[test]
fn only_one_in_trouble_is_said_under_the_list() {
    let held = SharedContainer {
        trouble: "its port 5432 on 127.0.0.1 is held by another program".into(),
        ..c(&["market"], 0)
    };
    let other = SharedContainer {
        name: "analytics".into(),
        ..held.clone()
    };
    let said = |all: &[SharedContainer]| -> Vec<String> {
        troubles(all).iter().map(Line::plain).collect()
    };
    assert_eq!(
        said(&[c(&[], 0), held.clone()]),
        ["postgres-18: its port 5432 on 127.0.0.1 is held by another program"]
    );
    assert_eq!(
        said(&[held, other]),
        ["postgres-18 and analytics: its port 5432 on 127.0.0.1 is held by another program"]
    );
}

#[test]
fn one_that_the_engine_does_not_have_is_said_under_the_list() {
    let all = [c(&["market", "shop"], 0)];
    let said = |has: &str| -> Vec<String> {
        let lines = not_made(&all, |n| n == has);
        lines.iter().map(Line::plain).collect()
    };
    assert!(said("shared.postgres-18").is_empty());
    assert_eq!(
        said("postgres-18"),
        [
            "postgres-18: market and shop use it; the engine has no container of it now, and the next connection makes one"
        ]
    );
}

#[test]
fn it_answers_to_its_name_its_address_and_its_name_in_the_engine() {
    let one = c(&[], 0);
    for asked in [
        "postgres-18",
        "shared.postgres-18",
        "postgres-18.shared.doze",
    ] {
        assert!(one.is(asked), "{asked}");
    }
    for asked in ["postgres", "shared", "market-postgres-18", ""] {
        assert!(!one.is(asked), "{asked}");
    }
}

#[test]
fn sleep_off_reset_and_rm_ask_and_say_whom_they_touch() {
    use SharedAct::{Delete, Off, On, Remove, Reset, Restart, Sleep};
    let (none, one, two) = (c(&[], 0), c(&["market"], 1), c(&["market", "shop"], 3));
    let asked = |act: SharedAct, c: &SharedContainer| {
        act.asks(c).map(|(said, question)| {
            let said: Vec<String> = said.iter().map(Line::plain).collect();
            format!("{} | {question}", said.join("\n"))
        })
    };
    for act in [Restart, On] {
        assert_eq!(asked(act, &two), None, "{act:?}");
    }
    let table = [
        (Sleep, &none, None),
        (
            Sleep,
            &one,
            Some("market uses it, and its open connection is cut | Put postgres-18 to sleep?"),
        ),
        (
            Sleep,
            &two,
            Some(
                "market and shop use it, and its 3 open connections are cut | Put postgres-18 to sleep?",
            ),
        ),
        (Off, &none, None),
        (
            Off,
            &two,
            Some(
                "market and shop use it, and cannot connect to it until it is on again | Turn postgres-18 off?",
            ),
        ),
        (
            Reset,
            &one,
            Some(
                "everything in postgres-18 is deleted, for market: it starts empty, and their tasks that need it run again | Reset postgres-18?",
            ),
        ),
        (
            Reset,
            &none,
            Some("everything in postgres-18 is deleted; no project uses it | Reset postgres-18?"),
        ),
        (
            Remove,
            &none,
            Some(
                "postgres-18 goes, with all that is in none of its volumes; no project uses it | Remove postgres-18?",
            ),
        ),
        (
            Delete,
            &none,
            Some(
                "postgres-18 goes, with its volumes and everything in them; no project uses it | Delete postgres-18?",
            ),
        ),
    ];
    for (act, c, want) in table {
        assert_eq!(asked(act, c).as_deref(), want);
    }
    let p = Reset.needs_a_yes(&two, &Invocation::doze());
    assert_eq!(p.code.exit, 9);
    assert_eq!(
        p.fix.as_deref(),
        Some("doze containers reset postgres-18 -y")
    );
    assert!(p.notes.concat().contains("market and shop"), "{p:?}");
}

#[test]
fn what_was_done_is_said_with_the_projects() {
    use SharedAct::{Delete, Off, On, Remove, Reset, Restart, Sleep};
    let inv = Invocation::doze();
    let two = c(&["market", "shop"], 3);
    let said = |act: SharedAct, c: &SharedContainer| {
        let (head, rest) = act.done(c, &inv);
        format!("{head} · {rest}")
    };
    let table = [
        (
            Sleep,
            "postgres-18 is asleep · market and shop use it; its 3 open connections were closed; a connection wakes it",
        ),
        (
            Restart,
            "postgres-18 restarted · market and shop use it; its 3 open connections were closed",
        ),
        (
            Off,
            "postgres-18 is off · market and shop use it; its 3 open connections were closed; nothing wakes it until doze containers on postgres-18",
        ),
        (
            On,
            "postgres-18 is on · market and shop use it; a connection wakes it",
        ),
        (
            Reset,
            "postgres-18 is empty · the tasks of market and shop that need it run again",
        ),
        (
            Remove,
            "postgres-18 is removed · what is in a volume of its own stays for the next one of this name",
        ),
        (
            Delete,
            "postgres-18 is deleted · a project that asks for it again gets a new, empty one",
        ),
    ];
    for (act, want) in table {
        assert_eq!(said(act, &two), want);
    }
    assert_eq!(
        said(Sleep, &c(&[], 0)),
        "postgres-18 is asleep · no project uses it; a connection wakes it"
    );
    let resting = SharedContainer {
        asleep: true,
        ..c(&["shop"], 0)
    };
    assert_eq!(
        said(Sleep, &resting),
        "postgres-18 is asleep already · shop uses it; a connection wakes it"
    );
}

#[test]
fn a_name_that_is_not_one_or_is_two_says_what_to_type() {
    let inv = Invocation::doze();
    let fix = |p: Problem| p.fix.unwrap();
    assert!(
        fix(two("postgres-18", SharedAct::Remove, &inv))
            .starts_with("doze containers rm shared.postgres-18,")
    );
    assert!(
        fix(mixed(&["a", "b"], SharedAct::Sleep, &inv)).starts_with("doze containers sleep a b,")
    );
    assert_eq!(
        fix(not_shared("x", SharedAct::Off, &inv)),
        "doze containers stop x"
    );
    assert_eq!(
        fix(unreached(
            "postgres-18",
            SharedAct::Reset,
            &Invocation::dzc()
        )),
        "doze containers reset postgres-18"
    );
}

/// Data goes only by the names a person saw, and what is left is not passed off as gone.
#[test]
fn a_reset_names_what_goes_and_what_is_left() {
    let item = |what: &str, name: &str, why: &str| doze_display::ResetItem {
        what: what.into(),
        name: name.into(),
        why: why.into(),
        ..doze_display::ResetItem::default()
    };
    let mut lost = Reset {
        deletes: vec![
            item("container", "shared.postgres-18", ""),
            item("volume", "shared.postgres-18.data", ""),
        ],
        empty: true,
        ..Reset::default()
    };
    let used = c(&["market"], 0);
    let says = |l: &Reset| -> Vec<String> { by_name(l, None).iter().map(Line::plain).collect() };
    let done = |l: &Reset| {
        let said = SharedAct::Reset.done(&used, &Invocation::doze());
        but_left(&used, l, said, None)
    };
    assert_eq!(
        says(&lost),
        ["it deletes container shared.postgres-18, volume shared.postgres-18.data"]
    );
    assert_eq!(done(&lost).0, "postgres-18 is empty");
    assert_eq!(stuck(&used, &lost), None);
    lost.leaves = vec![item("folder", "/work/pg", "a folder of this machine")];
    lost.empty = false;
    let left = "it leaves folder /work/pg (a folder of this machine), with what is in it";
    assert_eq!(says(&lost)[1], left);
    assert_eq!(
        done(&lost),
        (
            "postgres-18 was reset".to_owned(),
            format!("{left}; the tasks of market that need it run again")
        )
    );
    assert_eq!(says(&Reset::default()), ["there is nothing to delete"]);
    lost.refused = "the volume is mounted by peek too".into();
    let p = stuck(&used, &lost).unwrap();
    assert!(p.message.contains("nothing was deleted"), "{p:?}");
}

/// Another git branch may bring its doze.hcl back, so a person lets go of it, and `-y` does not.
#[test]
fn a_project_with_no_doze_hcl_is_let_go_of_by_a_person() {
    let mut one = c(&["market"], 0);
    let said = "market's folder /m has no doze.hcl now";
    one.unwritten = vec![Unwritten {
        dir: "/m".into(),
        said: said.into(),
    }];
    let inv = Invocation::doze();
    assert!(in_use(&one).is_none());
    for (act, question) in [
        (SharedAct::Remove, "Let market go, and remove postgres-18?"),
        (SharedAct::Delete, "Let market go, and delete postgres-18?"),
    ] {
        assert!(act.lets_go(&one));
        let (lines, asked) = act.asks(&one).unwrap();
        assert_eq!(asked, question);
        assert!(lines.iter().any(|l| l.plain() == said));
        let p = act.needs_a_yes(&one, &inv);
        assert_eq!(p.message, "postgres-18 is not deleted: market uses it");
        assert_eq!(
            p.fix.unwrap(),
            format!(
                "doze containers {} postgres-18, at a terminal, which asks",
                act.word()
            )
        );
    }
    assert!(!SharedAct::Off.lets_go(&one));
    // Another one has it in its doze.hcl.
    one.projects.push("shop".into());
    let p = in_use(&one).unwrap();
    assert_eq!(
        p.message,
        "postgres-18 is not deleted: market and shop use it"
    );
    assert!(p.notes.iter().any(|n| n == said));
}

/// Nobody uses it, so it can go; who used it is said first, for a project that was only moved.
#[test]
fn one_whose_projects_are_gone_can_go_and_says_who_they_were() {
    let mut one = c(&[], 0);
    one.gone = vec!["shop used it, from /code/shop, which is gone".into()];
    assert_eq!(in_use(&one), None);
    let (said, question) = SharedAct::Delete.asks(&one).unwrap();
    let said: Vec<String> = said.iter().map(Line::plain).collect();
    assert_eq!(said.last().unwrap(), &one.gone[0]);
    assert!(said[0].ends_with("; no project uses it"));
    assert_eq!(question, "Delete postgres-18?");
}
