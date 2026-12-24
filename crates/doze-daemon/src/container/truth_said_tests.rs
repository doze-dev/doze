//! What the stack says of a container block is the engine's phase (`truth::shown`): every surface that reads the
//! daemon (`doze status`, the app's stack page, its switch) and every one that reads the engine (`doze containers`,
//! the app's Containers page, `dzc`) say the same awake or asleep after any action, from any of them.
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

const ALL_SEEN: [Seen; 7] = [
    Seen::Unknown,
    Seen::Gone,
    Seen::Stopped,
    Seen::Asleep,
    Seen::Awake,
    Seen::Starting,
    Seen::Late,
];

/// Whether a state word reads awake, as the app and the CLI read it (`doze_display::State::awake`).
fn awake_word(word: &str) -> bool {
    matches!(word, "active" | "idle" | "booting")
}

/// The stack's word, row by row: the engine's phase decides awake or asleep; the instance adds only a wake under way,
/// a failure, a crash's restart.
#[test]
fn the_word_said_row_by_row() {
    // state → [unknown, gone, stopped, asleep, awake, starting, late]
    let rows: [(State, [&str; 7]); 7] = [
        (
            State::Reaped,
            [
                "unknown", "reaped", "reaped", "reaped", "active", "booting", "active",
            ],
        ),
        (
            State::Booting,
            [
                "unknown", "booting", "booting", "booting", "booting", "booting", "booting",
            ],
        ),
        (
            State::Active,
            [
                "unknown", "reaped", "reaped", "reaped", "active", "booting", "active",
            ],
        ),
        (
            State::Idle,
            [
                "unknown", "reaped", "reaped", "reaped", "idle", "booting", "idle",
            ],
        ),
        (
            State::Crashing,
            [
                "unknown", "crashing", "crashing", "crashing", "active", "booting", "active",
            ],
        ),
        (
            State::Failed,
            [
                "unknown", "failed", "failed", "failed", "active", "booting", "active",
            ],
        ),
        (
            State::Done,
            [
                "unknown", "reaped", "reaped", "reaped", "active", "booting", "active",
            ],
        ),
    ];
    for (state, want) in rows {
        for (i, seen) in ALL_SEEN.iter().enumerate() {
            assert_eq!(shown(state, *seen), want[i], "{state:?} engine {seen:?}");
        }
    }
    assert_eq!(rows.len(), ALL_STATES.len());
}

/// The stack's own instance never makes a container read awake that the engine has asleep, or asleep that it has
/// awake: only a wake under way (booting) reads awake ahead of the engine.
#[test]
fn awake_is_the_engines_for_every_state() {
    for state in ALL_STATES {
        for seen in ALL_SEEN {
            let said = shown(state, seen);
            if seen == Seen::Unknown {
                assert_eq!(said, "unknown");
                continue;
            }
            if state == State::Booting {
                continue;
            }
            assert_eq!(
                awake_word(said),
                seen.up(),
                "{state:?} engine {seen:?} said {said}"
            );
        }
    }
}

/// While nothing follows the engine nothing is decided on a guess.
#[test]
fn nothing_is_done_while_the_phase_is_unknown() {
    for state in ALL_STATES {
        for off in [false, true] {
            assert_eq!(reconcile(state, off, Seen::Unknown), Fix::Nothing);
        }
    }
    for asked in [Asked::Sleep, Asked::Off] {
        assert_eq!(after(asked, Seen::Unknown), Fix::Nothing);
    }
}

/// An action, from wherever it came, and the engine's phase and the stack's instance after it.
#[derive(Debug, Clone, Copy)]
enum Action {
    /// `doze sleep mail`, the app's Sleep now or `z`, `doze containers sleep post-mail`: the stack's daemon.
    StackSleep,
    /// `doze wake mail`, the app's Wake, a Shell started through the stack.
    StackWake,
    /// A connection to the port the engine publishes it on, an exec (a shell from `docker exec` or an older app),
    /// `docker start`: the engine wakes it behind the stack.
    EngineWake,
    /// The engine puts it to sleep behind the stack (`dzc sleep`, an engine restart that lost its process).
    EngineSleep,
    /// `docker stop` (or kill, or Compose's stop) of the stack's container, straight to the engine: a stop, not a
    /// crash. Its process waits to be stopped (`run.rs`), which the follower does.
    DockerStop,
    /// The daemon's connection to the engine drops.
    Disconnect,
    /// It connects again: every container looked at.
    Reconnect,
}

const ACTIONS: [Action; 7] = [
    Action::StackSleep,
    Action::StackWake,
    Action::EngineWake,
    Action::EngineSleep,
    Action::DockerStop,
    Action::Disconnect,
    Action::Reconnect,
];

/// The engine's own phase (what `doze containers` reads) and the daemon's instance and followed phase.
#[derive(Debug, Clone, Copy)]
struct World {
    engine: Seen,
    state: State,
    heard: Seen,
}

/// A fix done (`truth_run::apply`).
fn fixed(mut w: World, fix: Fix) -> World {
    match fix {
        Fix::Nothing => {}
        Fix::Adopt => w.state = State::Active,
        Fix::SleepThere => w.engine = Seen::Asleep,
        Fix::StopThere => w.engine = Seen::Stopped,
        // (A woken one is awake again whoever stopped it before.)
        Fix::SleepHere => w.state = State::Reaped,
    }
    w.heard = w.engine;
    w
}

/// The follower heard the engine (an event, or its look on connecting) and brought the instance to it.
fn followed(mut w: World) -> World {
    w.heard = w.engine;
    fixed(w, reconcile(w.state, false, w.heard))
}

fn act(w: World, a: Action) -> World {
    match a {
        Action::StackSleep => {
            // The process stops; a running one puts the container to sleep; then the engine is looked at.
            let mut w = w;
            if w.state.running() {
                w.engine = Seen::Asleep;
            }
            w.state = State::Reaped;
            w.heard = w.engine;
            fixed(w, after(Asked::Sleep, w.engine))
        }
        Action::StackWake => {
            // Aligned on a fresh look, then woken: its process starts (or attaches to) the container.
            let aligned = followed(w);
            assert_eq!(reconcile(aligned.state, false, aligned.heard), Fix::Nothing);
            World {
                engine: Seen::Awake,
                state: State::Active,
                heard: Seen::Awake,
            }
        }
        Action::EngineWake => followed(World {
            engine: Seen::Awake,
            ..w
        }),
        Action::EngineSleep => followed(World {
            engine: Seen::Asleep,
            ..w
        }),
        Action::DockerStop if w.engine == Seen::Awake => followed(World {
            engine: Seen::Halted,
            ..w
        }),
        // A stop of one not running changes nothing of the engine's; the follower still hears it.
        Action::DockerStop => followed(w),
        Action::Disconnect => World {
            heard: Seen::Unknown,
            ..w
        },
        Action::Reconnect => followed(w),
    }
}

/// Every action from every starting point, twice over: afterwards the daemon's word (`doze status`, the app's stack
/// page) and the engine's (`doze containers`, the Containers page) agree, and following again changes nothing.
#[test]
fn every_surface_says_the_same_after_every_action() {
    let starts = [
        (Seen::Asleep, State::Reaped),
        (Seen::Awake, State::Active),
        // The owner's case: the engine woke it behind a stack that had it asleep, unfollowed.
        (Seen::Awake, State::Reaped),
        (Seen::Asleep, State::Active),
    ];
    for (engine, state) in starts {
        for first in ACTIONS {
            for second in ACTIONS {
                let w0 = World {
                    engine,
                    state,
                    heard: engine,
                };
                let w = act(act(w0, first), second);
                let said = shown(w.state, w.heard);
                let case =
                    format!("{engine:?}/{state:?} then {first:?}, {second:?}: {w:?} said {said}");
                if w.heard == Seen::Unknown {
                    assert_eq!(said, "unknown", "{case}");
                    continue;
                }
                assert_eq!(awake_word(said), w.engine == Seen::Awake, "{case}");
                // A stop from outside is never read as a crash or a failure.
                assert!(!matches!(said, "crashing" | "failed"), "{case}");
                // Idempotent: the follower hearing it again does nothing.
                assert_eq!(reconcile(w.state, false, w.heard), Fix::Nothing, "{case}");
            }
        }
    }
}

/// The view carries the phase it was said from; one turned off says the engine's phase, its off beside it.
#[test]
fn the_view_says_the_engines_phase() {
    let i = doze_engine::Instance {
        name: "mail".into(),
        state: State::Reaped,
        ..Default::default()
    };
    let mut v = doze_control::InstanceView {
        state: "reaped".into(),
        ..Default::default()
    };
    crate::view::followed(&mut v, &i, &Seen::Awake.into());
    assert_eq!(
        (v.state.as_str(), v.container.as_str()),
        ("active", "awake")
    );
    let mut off = doze_control::InstanceView {
        disabled: true,
        ..Default::default()
    };
    crate::view::followed(&mut off, &i, &Seen::Stopped.into());
    assert_eq!(
        (off.state.as_str(), off.container.as_str(), off.disabled),
        ("reaped", "stopped", true)
    );
}

/// What the engine says of a late container reaches the stack as it is, and people as a condition of a running one: what
/// was missing, and that it is kept awake for its work.
#[test]
fn a_late_one_says_what_was_missing_wherever_a_person_looks() {
    let view = |state: &str, why: &str, setting_up: bool| {
        let v = serde_json::json!({"id": "5ea7", "name": "shop-pg", "image": "postgres:17",
            "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": "running", "created_ms": 1, "request": {},
            "sleep": {"rule": "never"},
            "ready": {"state": state, "probe": "port 5432", "within_ms": 60000, "why": why, "setting_up": setting_up}});
        serde_json::from_value::<doze_containers_proto::control::ContainerView>(v).unwrap()
    };
    let i = doze_engine::Instance {
        name: "pg".into(),
        state: State::Idle,
        ..Default::default()
    };
    let missing = "not ready within 60 s: port 5432 does not listen";
    let busy = format!("{missing}; still at work after an hour, so it is kept awake");
    for (why, setting_up) in [(missing, true), (busy.as_str(), true), (missing, false)] {
        let heard = Heard::of_view(Some(&view("not-ready", why, setting_up)));
        let late = heard.late.clone().unwrap();
        assert_eq!((late.why.as_str(), late.setting_up), (why, setting_up));
        let mut v = doze_control::InstanceView {
            kind: "container".into(),
            ..Default::default()
        };
        crate::view::followed(&mut v, &i, &heard);
        assert_eq!(
            (v.container.as_str(), v.healthy),
            ("not-ready", Some(false))
        );
        // A condition is what `doze status`, `doze why` and the app's row say of one that runs (`doze_display`).
        let said: Vec<&str> = v.checks.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(said, [why]);
    }
    // One that is ready says nothing of it, whatever else is in its view.
    let ready = Heard::of_view(Some(&view("ready", missing, true)));
    assert_eq!(ready, Seen::Awake.into());
}

/// `docker stop` of a stack's running container: said as stopped, never as a crash, and its instance stopped cleanly;
/// one off, or not running, is left as it is.
#[test]
fn a_stop_from_outside_stops_the_instance_and_is_no_crash() {
    for state in ALL_STATES {
        for off in [false, true] {
            let want = if !off && matches!(state, State::Active | State::Idle) {
                Fix::SleepHere
            } else {
                Fix::Nothing
            };
            assert_eq!(
                reconcile(state, off, Seen::Halted),
                want,
                "{state:?} off={off}"
            );
            // Said as a stop by itself is said.
            assert_eq!(
                shown(state, Seen::Halted),
                shown(state, Seen::Stopped),
                "{state:?}"
            );
        }
    }
    assert_eq!(Seen::Halted.word(), "stopped");
    let view = |by: Option<&str>| -> doze_containers_proto::control::ContainerView {
        serde_json::from_value(serde_json::json!({"id": "5ea7", "name": "post-mail", "image": "mailpit",
            "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "exited",
            "created_ms": 1, "request": {}, "sleep": {"rule": "never"}, "stopped_by": by}))
        .unwrap_or_else(|e| panic!("{e}"))
    };
    let mut v = view(None);
    assert_eq!(Seen::of_view(Some(&v)), Seen::Stopped, "exited by itself");
    v.stopped_by = Some("docker stop".into());
    assert_eq!(Seen::of_view(Some(&v)), Seen::Halted);
    assert_eq!(Seen::of_view(None), Seen::Gone);
}
