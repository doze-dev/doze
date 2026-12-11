//! The tables of `truth.rs`, row by row: every state of the stack's instance against every phase of the engine.
#![allow(clippy::indexing_slicing)]

use super::*;

const ALL_STATES: [State; 7] = [
    State::Reaped,
    State::Booting,
    State::Active,
    State::Idle,
    State::Crashing,
    State::Failed,
    State::Done,
];

const ALL_PHASES: [Option<ContainerPhase>; 7] = [
    None,
    Some(ContainerPhase::Created),
    Some(ContainerPhase::Running),
    Some(ContainerPhase::Asleep),
    Some(ContainerPhase::Waking),
    Some(ContainerPhase::Exited),
    Some(ContainerPhase::Dozing),
];

#[test]
fn every_engine_phase_reads_as_one_of_four() {
    let read: Vec<Seen> = ALL_PHASES.iter().map(|p| Seen::of(*p)).collect();
    assert_eq!(
        read,
        [
            Seen::Gone,
            Seen::Stopped,
            Seen::Awake,
            Seen::Asleep,
            Seen::Awake,
            Seen::Stopped,
            Seen::Awake,
        ]
    );
}

/// The divergence the owner met: post's daemon said `mail` reaped (asleep) while the engine ran post-mail. The stack
/// takes it up again instead of believing there is nothing to sleep.
#[test]
fn a_container_awake_behind_a_reaped_instance_is_adopted() {
    for state in [State::Reaped, State::Failed, State::Done] {
        assert_eq!(
            reconcile(state, false, Seen::Awake),
            Fix::Adopt,
            "{state:?}"
        );
    }
}

#[test]
fn the_table_row_by_row() {
    use Fix::{Adopt, Nothing, SleepHere, StopThere};
    // (state, off) → [gone, stopped, asleep, awake]
    let rows: [(State, bool, [Fix; 4]); 14] = [
        (State::Reaped, false, [Nothing, Nothing, Nothing, Adopt]),
        (State::Booting, false, [Nothing, Nothing, Nothing, Nothing]),
        (State::Active, false, [Nothing, Nothing, SleepHere, Nothing]),
        (State::Idle, false, [Nothing, Nothing, SleepHere, Nothing]),
        (State::Crashing, false, [Nothing, Nothing, Nothing, Nothing]),
        (State::Failed, false, [Nothing, Nothing, Nothing, Adopt]),
        (State::Done, false, [Nothing, Nothing, Nothing, Adopt]),
        (
            State::Reaped,
            true,
            [Nothing, Nothing, StopThere, StopThere],
        ),
        (State::Booting, true, [Nothing, Nothing, Nothing, Nothing]),
        (State::Active, true, [Nothing, Nothing, Nothing, Nothing]),
        (State::Idle, true, [Nothing, Nothing, Nothing, Nothing]),
        (State::Crashing, true, [Nothing, Nothing, Nothing, Nothing]),
        (
            State::Failed,
            true,
            [Nothing, Nothing, StopThere, StopThere],
        ),
        (State::Done, true, [Nothing, Nothing, StopThere, StopThere]),
    ];
    let seen = [Seen::Gone, Seen::Stopped, Seen::Asleep, Seen::Awake];
    for (state, off, want) in rows {
        for (i, s) in seen.iter().enumerate() {
            assert_eq!(
                reconcile(state, off, *s),
                want[i],
                "{state:?} off={off} engine {s:?}"
            );
        }
    }
    // Every state is in the table, on and off.
    assert_eq!(rows.len(), ALL_STATES.len() * 2);
}

/// Applied once, a fix leaves the two pictures agreeing: asked again, nothing is done.
#[test]
fn each_fix_settles_in_one_step() {
    for state in ALL_STATES {
        for off in [false, true] {
            for phase in ALL_PHASES {
                let seen = Seen::of(phase);
                let (state2, seen2) = match reconcile(state, off, seen) {
                    Fix::Nothing => continue,
                    Fix::Adopt => (State::Active, seen),
                    Fix::SleepThere => (state, Seen::Asleep),
                    Fix::StopThere => (state, Seen::Stopped),
                    Fix::SleepHere => (State::Reaped, seen),
                };
                assert_eq!(
                    reconcile(state2, off, seen2),
                    Fix::Nothing,
                    "{state:?} off={off} {phase:?}"
                );
            }
        }
    }
}

/// After the stack's sleep the engine must not have it awake; after its off, not up at all.
#[test]
fn a_verb_is_checked_against_the_engine() {
    use Fix::{Nothing, SleepThere, StopThere};
    let seen = [Seen::Gone, Seen::Stopped, Seen::Asleep, Seen::Awake];
    let sleep: Vec<Fix> = seen.iter().map(|s| after(Asked::Sleep, *s)).collect();
    assert_eq!(sleep, [Nothing, Nothing, Nothing, SleepThere]);
    let off: Vec<Fix> = seen.iter().map(|s| after(Asked::Off, *s)).collect();
    assert_eq!(off, [Nothing, Nothing, StopThere, StopThere]);
}
