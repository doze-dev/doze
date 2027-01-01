//! First starts whose block names no port, against the scripted engine: what shows that one is over, for which images, and
//! what is asked of the others.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::super::first_port::tests::{
    BLOCK, CHECK, Image, began_at, engine_with, its, mark, serves,
};
use super::super::judged_again::JudgedAgain;
use super::super::reset_tests::*;
use super::super::truth::{Heard, Seen};
use super::*;
use doze_engine::ready::Readiness as _;
use std::sync::Arc;

const WRONG: &str = "ready = exec(\"pg_isready -p 1\")";
const ONE: Image = |_, _| serves(&[5432]);
const TWO: Image = |_, _| serves(&[3306, 33060]);
const NONE: Image = |_, _| serves(&[]);
const SHUT: Option<&[u16]> = Some(&[]);

/// BLOCK without its port, and with `plus`.
fn block(plus: &str) -> String {
    BLOCK.replace("  port = 5432\n", "").replace("PLUS", plus)
}

fn begins(s: &Scratch, plus: &str, image: (bool, Image), at: u64) -> Arc<ContainerPlanner> {
    began_at(s, &block(plus), image, at)
}

/// A wait of a start, from its beginning to when it is awake: whether its first start is finished then, whether a stop of it
/// warns, and what it says it is.
struct Row {
    name: &'static str,
    plus: &'static str,
    image: (bool, Image),
    open: Option<&'static [u16]>,
    /// It has run for as long as one has to where nothing else shows that it is over.
    old: bool,
    finished: bool,
    warns: bool,
}

const fn row(name: &'static str, image: (bool, Image), open: Option<&'static [u16]>) -> Row {
    Row {
        name,
        plus: CHECK,
        image,
        open,
        old: false,
        finished: false,
        warns: true,
    }
}

#[tokio::test]
async fn what_a_wait_makes_of_one_without_a_port() {
    let over = |r: Row| Row {
        finished: true,
        warns: false,
        ..r
    };
    let rows = [
        over(row("its image's port listens", (true, ONE), Some(&[5432]))),
        over(row("the second of two", (true, TWO), Some(&[33060]))),
        over(Row {
            plus: "",
            ..row("no check, and its port listens", (true, ONE), Some(&[5432]))
        }),
        row("the server of its scripts answers", (true, ONE), SHUT),
        Row {
            plus: "",
            ..row("no check, at work", (true, ONE), SHUT)
        },
        Row {
            old: true,
            ..row("shut for long is no proof", (true, ONE), SHUT)
        },
        row("another port", (true, ONE), Some(&[9187])),
        row("its image exposes none", (true, NONE), Some(&[5432])),
        row("the engine does not say", (true, ONE), None),
        over(Row {
            old: true,
            ..row("exposes none, and ran for long", (true, NONE), SHUT)
        }),
        over(Row {
            old: true,
            ..row("the engine does not say, for long", (true, ONE), None)
        }),
        // A worker, a tool: nothing is asked of it, and it waits for nothing.
        over(row("sets nothing up", (false, ONE), SHUT)),
        over(Row {
            plus: "command = [\"sh\", \"-c\", \"pg_dump shop\"]",
            ..row("another program", (true, ONE), SHUT)
        }),
        over(Row {
            plus: "entrypoint = [\"/job\"]",
            ..row("another entrypoint", (true, NONE), None)
        }),
        Row {
            plus: "command = [\"postgres\", \"-c\", \"fsync=off\"]",
            ..row("its own program", (true, ONE), SHUT)
        },
        Row {
            plus: "entrypoint = [\"docker-entrypoint.sh\"]\n  command = [\"postgres\"]",
            ..row("its own entrypoint, written out", (true, ONE), SHUT)
        },
        Row {
            plus: "command = [\"sh\", \"-c\", \"exec docker-entrypoint.sh postgres\"]",
            ..row("its own entrypoint in a shell", (true, ONE), SHUT)
        },
        Row {
            plus: "command = [\"-c\", \"fsync=off\"]",
            ..row("words for its own program", (true, ONE), SHUT)
        },
        over(row("sets nothing up, exposes none", (false, NONE), None)),
    ];
    each_holds(rows.into()).await;
}

async fn each_holds(rows: Vec<Row>) {
    for r in rows {
        let s = Scratch::new("np-row");
        let at = if r.old { 5 } else { now_ms() };
        let plus = format!("{}\n  ready_timeout = \"1s\"", r.plus);
        let p = begins(&s, &plus, r.image, at);
        let _fake = engine_with(&s, &its("running", at, "ready", r.open));
        let began = Instant::now();
        assert!(p.wait().await.is_ok(), "{}: it is awake", r.name);
        if !r.image.0 || r.finished && (r.open.is_some() || r.plus.starts_with("entry")) {
            assert!(began.elapsed() < Duration::from_secs(1), "{}", r.name);
        }
        assert!(began.elapsed() < Duration::from_secs(5), "{}", r.name);
        assert_eq!(mark(&p).settled, r.finished, "{}", r.name);
        assert_eq!(p.is_unfinished(), r.warns, "{}", r.name);
        assert_eq!(p.first_start_runs().is_some(), r.warns, "{}", r.name);
        // Its time is over: nothing that needs it waits any longer, and it is not said to be at work.
        assert_eq!(p.is_at_work(), None, "{}", r.name);
        // What the app asks by before it stops one.
        p.heard(Heard::from(Seen::Awake));
        let word = if r.warns { "unfinished" } else { "" };
        assert_eq!(p.first_start_word(), word, "{}", r.name);
    }
}

/// The image's own program, however it is written, and the jobs that are none.
#[test]
fn which_blocks_run_another_program() {
    let s = Scratch::new("np-words");
    let its = serves(&[5432]);
    for (lines, another) in [
        ("", false),
        // As Compose files have it.
        (
            "entrypoint = [\"docker-entrypoint.sh\"]\ncommand = [\"postgres\"]",
            false,
        ),
        (
            "entrypoint = [\"docker-entrypoint.sh\"]\ncommand = [\"-c\", \"fsync=off\"]",
            false,
        ),
        (
            "entrypoint = [\"/usr/local/bin/docker-entrypoint.sh\"]\ncommand = [\"postgres\"]",
            false,
        ),
        (
            "entrypoint = [\"tini\", \"--\", \"docker-entrypoint.sh\"]\ncommand = [\"postgres\"]",
            false,
        ),
        (
            "entrypoint = [\"sh\", \"-c\", \"exec docker-entrypoint.sh \\\"$@\\\"\", \"--\"]\ncommand = [\"postgres\"]",
            false,
        ),
        (
            "command = [\"sh\", \"-c\", \"exec docker-entrypoint.sh postgres\"]",
            false,
        ),
        (
            "command = [\"sh\", \"-c\", \"echo hi; /usr/local/bin/docker-entrypoint.sh 'postgres' -c fsync=off\"]",
            false,
        ),
        ("command = [\"docker-entrypoint.sh\", \"postgres\"]", false),
        // Jobs.
        ("command = [\"pg_dump\", \"shop\"]", true),
        ("command = [\"psql\", \"-c\", \"select 1\"]", true),
        ("command = [\"sleep\", \"600\"]", true),
        ("command = [\"sh\", \"-c\", \"pg_dump shop\"]", true),
        (
            "command = [\"sh\", \"-c\", \"until pg_isready -h db; do sleep 1; done; psql -h db postgres\"]",
            true,
        ),
        (
            "command = [\"sh\", \"-c\", \"docker-entrypoint.sh pg_dump shop\"]",
            true,
        ),
        (
            "entrypoint = [\"docker-entrypoint.sh\"]\ncommand = [\"pg_dump\", \"shop\"]",
            true,
        ),
        (
            "entrypoint = [\"/usr/bin/env\"]\ncommand = [\"postgres\"]",
            true,
        ),
        ("entrypoint = [\"/job\"]", true),
    ] {
        let p = planner(&s.0, &block(lines));
        assert_eq!(p.runs_another(&its), another, "{lines}");
    }
    // One whose entrypoint is a text for a shell, written out as it is, and one that has none.
    let text = ["sh", "-c", "exec /run.sh all"].map(str::to_owned).to_vec();
    let p = planner(
        &s.0,
        &block("entrypoint = [\"sh\", \"-c\", \"exec /run.sh all\"]"),
    );
    let of = |entrypoint| Serves {
        entrypoint,
        ..serves(&[5432])
    };
    assert!(!p.runs_another(&of(text)));
    assert!(p.runs_another(&of(Vec::new())));
}

/// What needs it waits while its time goes on, as for a port of its own.
#[tokio::test]
async fn what_needs_it_waits_for_its_images_port() {
    let s = Scratch::new("np-needs");
    let plus = format!("{CHECK}\n  ready_timeout = \"2s\"");
    let p = begins(&s, &plus, (true, TWO), 5);
    let _fake = engine_with(&s, &its("running", 5, "ready", SHUT));
    let me = p.clone();
    let wait = tokio::spawn(async move { me.wait().await.is_ok() });
    tokio::time::sleep(Duration::from_millis(700)).await;
    let why = p.is_at_work().unwrap();
    let nothing = "nothing listens on port 3306 or 33060 of its image yet";
    assert!(why.contains(nothing), "{why}");
    assert!(wait.await.unwrap());
    assert_eq!(p.is_at_work(), None);
    let way = p.way_out();
    for what in ["`port = …`", "doze logs db", "doze up --as-is db"] {
        assert!(way.contains(what), "{way}");
    }
}

/// A `port` was there and is taken out, or there was none: a check that is corrected finishes nothing while the image's port is
/// shut, and nothing at all where no port can show it.
#[test]
fn a_corrected_check_alone_finishes_nothing() {
    let of = |plus: &str, port: bool| match port {
        true => BLOCK.replace("PLUS", plus),
        false => block(plus),
    };
    let shut =
        JudgedAgain::NotYet("nothing listens on port 5432 of its image for others yet".into());
    for (row, (was, is), exposes, open, want) in [
        ("never a port", (false, false), ONE, SHUT, shut.clone()),
        ("taken out", (true, false), ONE, SHUT, shut),
        (
            "over",
            (false, false),
            ONE,
            Some(&[5432][..]),
            JudgedAgain::Finished,
        ),
        (
            "taken out, over",
            (true, false),
            ONE,
            Some(&[5432]),
            JudgedAgain::Finished,
        ),
        (
            "one is named",
            (false, true),
            NONE,
            Some(&[5432]),
            JudgedAgain::Finished,
        ),
        (
            "exposes none",
            (false, false),
            NONE,
            Some(&[5432]),
            JudgedAgain::Another,
        ),
        (
            "nobody can tell",
            (false, false),
            ONE,
            None,
            JudgedAgain::Another,
        ),
        (
            "the same with a port",
            (true, true),
            ONE,
            None,
            JudgedAgain::Another,
        ),
    ] {
        let s = Scratch::new("np-judge");
        let at = now_ms();
        let p = began_at(&s, &of(WRONG, was), (true, exposes), at);
        let _fake = engine_with(&s, &its("running", at, "ready", open));
        p.heard(Heard::from(Seen::Awake));
        assert_ne!(p.first_start_word(), "", "{row}");
        let now = planner(&s.0, &of(CHECK, is));
        let said = p.judged_again(&now).unwrap();
        // The app asks about it until it is finished, and no longer.
        let asks = !p.first_start_word().is_empty();
        assert_eq!(asks, said != JudgedAgain::Finished, "{row}");
        assert_eq!(mark(&p).settled, said == JudgedAgain::Finished, "{row}");
        assert_eq!(said, want, "{row}");
    }
}

/// Its check passes only after its time was over: that is no more of a proof then.
#[test]
fn a_check_that_passes_late_finishes_nothing_alone() {
    for (row, exposes, open, finished) in [
        ("shut", ONE, SHUT, false),
        ("open", ONE, Some(&[5432][..]), true),
        ("exposes none", NONE, SHUT, false),
    ] {
        let s = Scratch::new("np-late");
        let at = now_ms();
        let p = begins(&s, CHECK, (true, exposes), at);
        let _fake = engine_with(&s, &its("running", at, "ready", open));
        p.is_late();
        p.passes_late();
        assert_eq!(mark(&p).settled, finished, "{row}");
        assert_eq!(p.first_start_runs().is_some(), !finished, "{row}");
    }
}

/// It ended before it was ready: there was no set-up to cut, and the next start asks nothing.
#[test]
fn a_job_that_ended_is_not_said_to_be_cut_off() {
    for (row, plus, cut) in [
        ("a job", "command = [\"pg_dump\", \"--version\"]", false),
        ("its image's program", "command = [\"postgres\"]", true),
    ] {
        let s = Scratch::new("np-ended");
        let p = begins(&s, plus, (true, ONE), now_ms());
        p.heard(Heard::from(Seen::Stopped));
        assert_eq!(p.is_cut_off(), cut, "{row}");
    }
}

/// Stopped within that time: the next start asks, the copy first, and says that it may be either.
#[test]
fn one_stopped_before_anything_showed_it_is_asked_about() {
    let s = Scratch::new("np-stop");
    let at = now_ms();
    let p = begins(&s, CHECK, (true, NONE), at);
    {
        let _fake = engine_with(&s, &its("running", at, "ready", SHUT));
        p.is_awake_unseen();
    }
    let _fake = engine_with(&s, &its("asleep", at, "", SHUT));
    let why = p.unfinished().unwrap().refusal();
    assert!(why.contains("or only partly set up"), "{why}");
    // No connection wakes it, and there is nothing to cut any more.
    p.heard(Heard::from(Seen::Asleep));
    assert!(p.is_cut_off());
    assert_eq!(p.first_start_word(), "");
    let at = |what: &str| why.find(what).unwrap_or_else(|| panic!("{what}: {why}"));
    assert!(at("doze backup db") < at("doze up --as-is db"), "{why}");
}
