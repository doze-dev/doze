//! What a start and a backup do, over every combination of what can be noted of a container's volumes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;

fn cut() -> Cut {
    Cut {
        how: "it was stopped before it was ready".into(),
        said: Vec::new(),
    }
}

fn every_came() -> Vec<Came> {
    let all = vec![
        Came::Unknown,
        Came::New,
        Came::Begun,
        Came::Half(cut()),
        Came::AsItIs,
    ];
    for came in &all {
        // One that is added belongs in the list above, and in the tables below.
        match came {
            Came::Unknown | Came::New | Came::Begun | Came::Half(_) | Came::AsItIs => {}
        }
    }
    all
}

const KEEPS: [Keeps; 3] = [Keeps::Elsewhere, Keeps::Own, Keeps::SetsUp];

fn mark(volume: &str, settled: bool, came: &Came, keeps: Keeps) -> Mark {
    Mark {
        volume: volume.into(),
        id: volume.into(),
        settled,
        came: came.clone(),
        keeps,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    Goes,
    Looks,
    Refused,
}

fn of(judged: &Judged) -> Start {
    match judged {
        Judged::Goes => Start::Goes,
        Judged::Looks(_) => Start::Looks,
        Judged::Refused(..) => Start::Refused,
    }
}

/// (settled, how far it came, what the image does with it): what a start does and what a backup does, asleep and running.
#[test]
fn every_combination_of_one_volume() {
    use Copies::{AsAny, Named, Waits};
    use Start::{Goes, Looks, Refused};
    let row = |settled: bool, came: &Came, keeps: Keeps| match (settled, came, keeps) {
        // It was ready once: nothing else counts.
        (true, ..) => ((Goes, AsAny), (Goes, AsAny)),
        // Unknown: of an older doze.
        (false, Came::Unknown | Came::New | Came::AsItIs, _) => ((Goes, AsAny), (Goes, AsAny)),
        (false, Came::Begun, Keeps::Elsewhere) => ((Goes, AsAny), (Goes, AsAny)),
        (false, Came::Begun, Keeps::Own) => ((Looks, AsAny), (Goes, AsAny)),
        (false, Came::Begun, Keeps::SetsUp) => ((Looks, Named), (Goes, Waits)),
        (false, Came::Half(_), _) => ((Refused, Named), (Goes, Named)),
    };
    for (came, keeps) in every_came().iter().flat_map(|c| KEEPS.map(|k| (c, k))) {
        for settled in [false, true] {
            let marks = [mark("data", settled, came, keeps)];
            let (asleep, running) = row(settled, came, keeps);
            for (runs, (start, copy)) in [(false, asleep), (true, running)] {
                let which = format!("settled: {settled}, {came:?}, {keeps:?}, runs: {runs}");
                assert_eq!(of(&judged(&marks, runs)), start, "{which}");
                assert_eq!(copied(&marks, runs), copy, "{which}");
            }
        }
    }
}

/// Two volumes, each noted in any way: what is refused is always a half made one that was never ready, and one that runs is
/// never refused.
#[test]
fn every_combination_of_two_volumes() {
    let mut each = Vec::new();
    for (came, keeps) in every_came().iter().flat_map(|c| KEEPS.map(|k| (c, k))) {
        each.push((false, came.clone(), keeps));
        each.push((true, came.clone(), keeps));
    }
    for (one, two) in each.iter().flat_map(|a| each.iter().map(move |b| (a, b))) {
        let marks = [
            mark("one", one.0, &one.1, one.2),
            mark("two", two.0, &two.1, two.2),
        ];
        let names = |of: &dyn Fn(&Mark) -> bool| -> Vec<String> {
            let its = marks.iter().filter(|m| !m.settled && of(m));
            its.map(|m| m.volume.clone()).collect()
        };
        let half = names(&|m| m.came.is_half());
        let begun = names(&|m| m.came == Came::Begun && m.keeps != Keeps::Elsewhere);
        let good = marks.iter().any(|m| m.settled || m.came == Came::AsItIs);
        assert_eq!(judged(&marks, true), Judged::Goes, "{marks:?}");
        match judged(&marks, false) {
            Judged::Refused(volumes, _) => {
                assert!(volumes == half && !half.is_empty(), "{marks:?}")
            }
            Judged::Looks(volumes) => {
                assert_eq!(volumes, begun, "{marks:?}");
                assert!(half.is_empty() && !good, "{marks:?}");
            }
            Judged::Goes => {
                assert!(half.is_empty(), "{marks:?}");
                assert!(begun.is_empty() || good, "{marks:?}");
            }
        }
    }
}

/// Half made is only what began, was written to, and belongs to an image that sets itself up on its first start alone.
#[test]
fn a_look_says_something_only_of_one_that_began() {
    for (came, keeps) in every_came().iter().flat_map(|c| KEEPS.map(|k| (c, k))) {
        for written in [false, true] {
            let now = match (came, keeps, written) {
                (Came::Begun, Keeps::SetsUp, true) => Came::Half(cut()),
                (Came::Begun, ..) => Came::New,
                (came, ..) => came.clone(),
            };
            let is = came.clone().looked(keeps, written, &cut());
            assert_eq!(is, now, "{came:?} {keeps:?} {written}");
        }
    }
}

#[test]
fn a_start_begins_only_a_new_one_and_a_copy_of_one_that_was_being_set_up_is_half_made() {
    for (came, keeps) in every_came().iter().flat_map(|c| KEEPS.map(|k| (c, k))) {
        let begins = match came {
            Came::New => Came::Begun,
            came => came.clone(),
        };
        assert_eq!(came.clone().begins(), begins);
        let restored = came.clone().restored(keeps);
        match (came, keeps) {
            (Came::Begun, Keeps::SetsUp) => assert!(restored.is_half()),
            (came, _) => assert_eq!(&restored, came),
        }
    }
}

#[test]
fn each_is_read_as_it_was_written() {
    for came in every_came() {
        assert_eq!(Came::read(came.json().as_ref()), Some(came));
    }
    // Of a newer doze: not known, which is not the same as nothing.
    assert_eq!(Came::read(Some(&serde_json::json!("odd"))), None);
}

/// A blog whose database was down is not broken, and is not called so.
#[test]
fn the_warning_says_what_happened_and_no_more() {
    let said = told(false, &[]).goes_on();
    assert!(
        said.starts_with("db was stopped before it was ready the first time"),
        "{said}"
    );
    assert!(
        said.contains("`doze reset db` begins with an empty volume, and deletes what is in it"),
        "{said}"
    );
    for word in ["half", "partly", "broken", "damaged"] {
        assert!(!said.contains(word), "{said}");
    }
    assert!(is_warning(&format!("doze daemon: {said}")) && !is_refusal(&said));
    assert!(!is_warning(&told(false, &[]).refusal()));
}

fn told(shared: bool, said: &[&str]) -> Unfinished {
    Unfinished {
        block: "db".into(),
        shared,
        volumes: vec!["shop-db-data".into()],
        cut: Cut {
            said: said.iter().map(|s| (*s).to_owned()).collect(),
            ..cut()
        },
    }
}

#[test]
fn a_refusal_names_what_happened_then_every_way_out() {
    let why = told(false, &[]).refusal();
    let lines: Vec<&str> = why.lines().collect();
    assert_eq!(
        lines[0],
        "the first start of db was not finished: it was stopped before it was ready"
    );
    assert!(
        lines[1].starts_with("fix: `doze reset db` deletes"),
        "{why}"
    );
    assert!(lines[1].contains("doze backup db"), "{why}");
    assert!(lines[1].contains("doze up --as-is db"), "{why}");
    assert!(lines[2].contains("shop-db-data"), "{why}");
    let shared = told(true, &[]).refusal();
    assert!(shared.contains("`doze containers reset db`"), "{shared}");
}

#[test]
fn a_mistake_in_a_script_is_said_with_what_the_program_said() {
    let why = told(false, &["ERROR:  syntax error at or near \"CREAT\""]).refusal();
    assert!(
        why.contains("\nit said: ERROR:  syntax error at or near \"CREAT\""),
        "{why}"
    );
    assert!(
        why.contains("fix: after correcting that, `doze reset db`"),
        "{why}"
    );
}

#[test]
fn a_refusal_is_known_by_its_first_line_alone() {
    assert!(is_refusal(&told(false, &[]).refusal()));
    // As a client that says which service it is.
    assert!(is_refusal(&format!("db: {}", told(true, &[]).refusal())));
    assert!(!is_refusal("exited (1)"));
    let printed = "exited (1)\nthe first start of db was not finished: a program can print that";
    assert!(!is_refusal(printed));
}
