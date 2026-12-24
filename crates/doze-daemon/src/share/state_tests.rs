//! Every cell of `state.rs`'s table, and every run of commands cut off at any point.
#![allow(clippy::unwrap_used)]

use super::{Do, Input, Made, Now, Phase, Removing, step};

const NOW: Now<'_> = Now {
    data: "d1",
    setup: "s1",
};
const AGAIN: Removing = Removing { forget: false };
const FORGET: Removing = Removing { forget: true };

fn made(id: &str, data: &str, setup: &str) -> Phase {
    Phase::Made(Made {
        id: id.into(),
        data: data.into(),
        setup: setup.into(),
    })
}

/// The rows, by name.
fn rows() -> [(&'static str, Option<Phase>); 7] {
    [
        ("none", None),
        ("wanted", Some(Phase::Wanted)),
        ("made", Some(made("old", "d1", "s1"))),
        ("other text", Some(made("old", "d1", "s0"))),
        ("other data", Some(made("old", "d0", "s1"))),
        ("removing", Some(Phase::Removing(AGAIN))),
        ("forgetting", Some(Phase::Removing(FORGET))),
    ]
}

/// A cell: the phase after, and what to do.
type Cell = Option<(Option<Phase>, Do)>;

/// The columns of what is asked: each one's cells, in the order of [`rows`].
fn asked() -> Vec<(Input<'static>, [Cell; 7])> {
    let to = |phase, what| Some((Some(phase), what));
    let same = |what| rows().map(|(_, phase)| Some((phase, what)));
    let [none, wanted, is_made, text, data, removing, _] = same(Do::Nothing);
    let removes = || to(Phase::Removing(AGAIN), Do::Remove);
    let forgets = || to(Phase::Removing(FORGET), Do::Remove);
    vec![
        (
            Input::Join,
            [
                to(Phase::Wanted, Do::Nothing),
                wanted,
                is_made.clone(),
                text,
                data,
                removing,
                to(Phase::Removing(AGAIN), Do::Nothing),
            ],
        ),
        (
            Input::Serve(NOW),
            [
                none,
                to(Phase::Wanted, Do::Setup),
                is_made,
                to(made("old", "d1", "s0"), Do::Setup),
                to(made("old", "d0", "s1"), Do::Setup),
                removes(),
                forgets(),
            ],
        ),
        (
            Input::Reset(AGAIN),
            [
                Some((None, Do::Refuse)),
                removes(),
                removes(),
                removes(),
                removes(),
                removes(),
                removes(),
            ],
        ),
        (
            Input::Reset(FORGET),
            [
                Some((None, Do::Refuse)),
                forgets(),
                forgets(),
                forgets(),
                forgets(),
                forgets(),
                forgets(),
            ],
        ),
    ]
}

/// The columns of how a command ended. `None`: a "–".
fn ended() -> Vec<(Input<'static>, [Cell; 7])> {
    let ok = Input::SetupOk {
        now: NOW,
        id: "new",
    };
    let to = |phase, what| Some((Some(phase), what));
    let [_, wanted, is_made, text, data, removing, forgetting] =
        rows().map(|(_, phase)| Some((phase, Do::Nothing)));
    vec![
        (
            ok,
            [
                None,
                to(made("new", "d1", "s1"), Do::Nothing),
                None,
                to(made("old", "d1", "s1"), Do::Nothing),
                to(made("new", "d1", "s1"), Do::Nothing),
                None,
                None,
            ],
        ),
        (
            Input::Failed,
            [None, wanted, is_made, text, data, removing, forgetting],
        ),
        (
            Input::RemoveOk,
            [
                None,
                None,
                None,
                None,
                None,
                to(Phase::Wanted, Do::Nothing),
                Some((None, Do::Nothing)),
            ],
        ),
    ]
}

#[test]
fn every_cell_is_as_the_table_has_it() {
    for (input, cells) in asked().into_iter().chain(ended()) {
        for ((row, phase), want) in rows().into_iter().zip(cells) {
            assert_eq!(step(phase.as_ref(), input), want, "{row}, {input:?}");
        }
    }
}

/// What the container has of the stack's: the data it was made in, and by which text.
type Inside = Option<(&'static str, &'static str)>;

/// Runs a part to its end from `phase`, the daemon gone after `stop` steps; a command cut off may or may not have done
/// its work (`half`). What is recorded and what is inside then.
fn run(
    mut phase: Option<Phase>,
    mut inside: Inside,
    stop: usize,
    half: bool,
) -> (Option<Phase>, Inside) {
    for at in 0.. {
        let (next, what) = step(phase.as_ref(), Input::Serve(NOW)).unwrap();
        phase = next;
        let cut = at >= stop;
        let after = match what {
            Do::Nothing | Do::Refuse => return (phase, inside),
            Do::Setup if cut && !half => return (phase, inside),
            Do::Remove if cut && !half => return (phase, inside),
            Do::Setup => {
                inside = Some(("d1", "s1"));
                Input::SetupOk {
                    now: NOW,
                    id: "new",
                }
            }
            Do::Remove => {
                inside = None;
                Input::RemoveOk
            }
        };
        if cut {
            return (phase, inside);
        }
        phase = step(phase.as_ref(), after).unwrap().0;
    }
    unreachable!("it ends")
}

/// Stopped at any step, with the command it was in done or not, and started again: it ends as one that was never
/// stopped, and what is recorded as made is there.
#[test]
fn a_part_cut_off_at_any_step_ends_as_if_it_was_not() {
    for (row, phase) in rows() {
        let inside = match &phase {
            None => None,
            Some(Phase::Made(m)) if m.data == "d1" => Some(("d1", "old")),
            _ => None,
        };
        let whole = run(phase.clone(), inside, usize::MAX, false);
        for stop in 0..4 {
            for half in [false, true] {
                let (left, then) = run(phase.clone(), inside, stop, half);
                if let Some(Phase::Made(m)) = &left
                    && m.data == "d1"
                    && m.setup == "s1"
                {
                    assert!(then.is_some(), "{row}: said to be made, and is not");
                }
                assert_eq!(
                    run(left, then, usize::MAX, false),
                    whole,
                    "{row}, {stop}, {half}"
                );
            }
        }
    }
}

#[test]
fn a_phase_is_written_as_the_design_has_it() {
    let written = |p: &Phase| serde_json::to_string(p).unwrap();
    assert_eq!(written(&Phase::Wanted), r#""wanted""#);
    assert_eq!(
        written(&made("a", "b", "c")),
        r#"{"made":{"id":"a","data":"b","setup":"c"}}"#
    );
    assert_eq!(
        written(&Phase::Removing(FORGET)),
        r#"{"removing":{"forget":true}}"#
    );
}
