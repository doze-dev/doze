//! The storyboard's transitions (page 5, moves 1-3 and 5-8) as event scripts over the fold: each frame is what
//! the engine says at a time after the move began, and [`at`] folds a script up to a frame with time injected,
//! so a test reads every in-between the way the app draws it and a shot draws any frame (`--engine move-N-K`).
//! Move 4 is a browser's page, not the app's.

use doze_containers_client::control::{ContainerPhase, ContainerView, EngineView, Event, VmPhase};
use serde_json::{Value, json};

use super::fixtures::{day, evening};
use super::state::EngineState;

/// One frame of a move: its label on the board and the events that arrive by then.
#[derive(Debug, Clone)]
pub struct Frame {
    /// `0 ms`, `702 ms`, `5 s later`.
    pub label: &'static str,
    /// Milliseconds after the move began.
    pub t_ms: u64,
    /// What the engine says at that moment (their times are set when folded).
    pub events: Vec<Value>,
}

fn container(c: &ContainerView) -> Value {
    let mut v = serde_json::to_value(c).unwrap_or(Value::Null);
    if let Some(m) = v.as_object_mut() {
        m.insert("event".into(), json!("container"));
    }
    v
}

fn engine(e: &EngineView) -> Value {
    let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
    if let Some(m) = v.as_object_mut() {
        m.insert("event".into(), json!("engine"));
    }
    v
}

fn frame(label: &'static str, t_ms: u64, events: Vec<Value>) -> Frame {
    Frame {
        label,
        t_ms,
        events,
    }
}

fn named(e: &EngineState, name: &str) -> Option<ContainerView> {
    let c = e.containers.iter().find(|c| c.name == name);
    c.map(|c| c.view.clone())
}

/// Move 1: blog-db-1, asleep, is woken by a connection: while it wakes the engine says what for (`waking_for`); the
/// whole wait is said for 5 s, then the reason is the present, then the countdown from the engine's idle clock.
fn wake_by_connection() -> Option<(EngineState, Vec<Frame>)> {
    let before = day();
    let db = named(&before, "blog-db-1")?;
    let waking = ContainerView {
        phase: ContainerPhase::Waking,
        waking_for: Some("published port 5432".into()),
        ..db.clone()
    };
    let awake = ContainerView {
        phase: ContainerPhase::Running,
        memory_bytes: Some(61 << 20),
        connections: Some(1),
        ..db.clone()
    };
    // Its last connection closed a second before the frame (set from the move's start when folded).
    let idle = ContainerView {
        connections: Some(0),
        idle_since_ms: Some(5_703),
        ..awake.clone()
    };
    let woke = json!({"event": "wake", "cause": "published port 5432", "took_ms": 702,
        "stages": [["engine", 431], ["container", 271]], "container": db.id});
    Some((
        before,
        vec![
            frame("before", 0, Vec::new()),
            frame("0 ms", 1, vec![container(&waking)]),
            frame("702 ms", 703, vec![container(&awake), woke]),
            frame("5 s later", 5_703, Vec::new()),
            frame("idle", 6_703, vec![container(&idle)]),
        ],
    ))
}

/// Move 2: blog-db-1 falls asleep after its idle time; frozen first, then stopped; then the engine's own clock.
fn fall_asleep() -> Option<(EngineState, Vec<Frame>)> {
    let mut before = day();
    let db = named(&before, "blog-db-1")?;
    let awake = ContainerView {
        phase: ContainerPhase::Running,
        memory_bytes: Some(61 << 20),
        last_memory_bytes: None,
        slept_at_ms: None,
        ..db.clone()
    };
    if let Some(slot) = before.containers.iter_mut().find(|c| c.name == "blog-db-1") {
        slot.view = awake.clone();
    }
    let dozing = ContainerView {
        phase: ContainerPhase::Dozing,
        ..awake.clone()
    };
    let asleep = ContainerView {
        phase: ContainerPhase::Asleep,
        memory_bytes: None,
        last_memory_bytes: Some(64 << 20),
        ..awake.clone()
    };
    Some((
        before,
        vec![
            frame("4:59 idle", 0, Vec::new()),
            frame("5:00", 1_000, vec![container(&dozing)]),
            frame("5:30", 31_000, vec![container(&asleep)]),
        ],
    ))
}

/// Move 3: the engine wakes from cold through its steps.
fn engine_wakes() -> Option<(EngineState, Vec<Frame>)> {
    let before = evening();
    let v = before.engine.clone()?;
    let step = |s: &str| EngineView {
        vm: VmPhase::Waking,
        step: Some(s.to_owned()),
        ..v.clone()
    };
    let awake = EngineView {
        vm: VmPhase::Awake,
        step: None,
        footprint_bytes: 140 << 20,
        // Awake from this frame: 0 is set to the frame's time when folded.
        since_ms: Some(0),
        ..v.clone()
    };
    let woke = json!({"event": "wake", "cause": "control: engine.wake", "took_ms": 431,
        "stages": [["boot", 210], ["agent", 120], ["mounts", 101]]});
    Some((
        before,
        vec![
            frame("before", 0, Vec::new()),
            frame("0 ms", 1, vec![engine(&step("boot"))]),
            frame("210 ms", 211, vec![engine(&step("agent"))]),
            frame("330 ms", 331, vec![engine(&step("mounts"))]),
            frame("431 ms", 432, vec![engine(&awake), woke]),
        ],
    ))
}

/// Move 6: the last container stopped; the engine stays warm, then sleeps.
fn engine_sleeps() -> Option<(EngineState, Vec<Frame>)> {
    let mut before = day();
    before.containers.clear();
    let v = before.engine.clone()?;
    let warm = |left_ms: u64| EngineView {
        running: 0,
        last_wake: None,
        sleeps_at_ms: Some(left_ms),
        ..v.clone()
    };
    let stopping = EngineView {
        vm: VmPhase::Stopping,
        running: 0,
        ..v.clone()
    };
    let asleep = EngineView {
        vm: VmPhase::Asleep,
        running: 0,
        footprint_bytes: 0,
        // Set to the frame's time when folded.
        since_ms: Some(0),
        ..v.clone()
    };
    // Under memory pressure it sleeps before its window ran out, and says why.
    let early = EngineView {
        slept_because: Some("memory was short".into()),
        ..asleep.clone()
    };
    // The sleeping time is absolute: set from the move's start when folded (see `at`).
    Some((
        before,
        vec![
            frame("0", 0, vec![engine(&warm(1_800_000))]),
            frame("29:59", 1_799_000, Vec::new()),
            frame("30:00", 1_800_000, vec![engine(&stopping)]),
            frame("30:01", 1_801_000, vec![engine(&asleep)]),
            frame("any time", 1_801_000, vec![engine(&early)]),
        ],
    ))
}

/// Move 7: Sleep now pressed while four containers run: they are stopped, not put to sleep. The engine says the app
/// stopped them and put it to sleep (the client's name; it does not tell Sleep now from Stop).
fn sleep_by_hand() -> Option<(EngineState, Vec<Frame>)> {
    let before = day();
    let v = before.engine.clone()?;
    let stopping = EngineView {
        vm: VmPhase::Stopping,
        ..v.clone()
    };
    let asleep = EngineView {
        vm: VmPhase::Asleep,
        running: 0,
        footprint_bytes: 0,
        // Set to the frame's time when folded.
        since_ms: Some(0),
        last_wake: None,
        slept_because: Some("asked by app".into()),
        ..v.clone()
    };
    let mut gone: Vec<Value> = before
        .containers
        .iter()
        .filter(|c| c.phase == ContainerPhase::Running)
        .map(|c| {
            container(&ContainerView {
                phase: ContainerPhase::Exited,
                exit_code: Some(0),
                memory_bytes: None,
                stopped_by: Some("app".into()),
                connections: None,
                idle_since_ms: None,
                ..c.view.clone()
            })
        })
        .collect();
    gone.push(engine(&asleep));
    Some((
        before,
        vec![
            frame("click", 0, Vec::new()),
            frame("0 ms", 1, vec![engine(&stopping)]),
            frame("≤ 10 s", 10_000, gone),
        ],
    ))
}

/// Move 8: a wake that fails at boot; the notice and the tiles say why.
fn wake_fails() -> Option<(EngineState, Vec<Frame>)> {
    let before = evening();
    let v = before.engine.clone()?;
    let waking = EngineView {
        vm: VmPhase::Waking,
        step: Some("boot".into()),
        ..v.clone()
    };
    let failed = EngineView {
        vm: VmPhase::Failed,
        step: Some("boot".into()),
        ..v.clone()
    };
    let notice = json!({"event": "needs-you", "code": "host", "kind": "wake-failed", "since_ms": 0,
        "message": "The containers engine could not wake, at boot: the data folder is not on an APFS disk"});
    Some((
        before,
        vec![
            frame("0 ms", 0, vec![engine(&waking)]),
            frame("12 ms", 12, vec![engine(&failed), notice]),
        ],
    ))
}

/// Move 5: `docker compose up` pulls redis:8: found, its layers arrive, converted, ready.
fn pull_arrives() -> Option<(EngineState, Vec<Frame>)> {
    let layer = |n: u8, state: &str| {
        json!({"event": "pull", "step": "layer", "digest": format!("sha256:{}", format!("{n:02x}").repeat(32)),
               "state": state, "reference": "redis:8"})
    };
    let ready = json!({"event": "pull", "step": "ready", "digest": format!("sha256:{}", "e1".repeat(32)),
        "references": ["redis:8"], "platform": {"os": "linux", "architecture": "arm64"},
        "unique_bytes": 41u64 << 20, "shared_bytes": 0, "pulled_ms": 0});
    Some((
        day(),
        vec![
            frame(
                "0 s",
                0,
                vec![
                    json!({"event": "pull", "step": "resolved", "layers": 6, "bytes": 43_000_000u64, "reference": "redis:8"}),
                ],
            ),
            frame(
                "1 s",
                1000,
                vec![layer(1, "cached"), layer(2, "done"), layer(3, "fetching")],
            ),
            frame(
                "4 s",
                4000,
                (3..=5)
                    .map(|n| layer(n, "done"))
                    .chain([layer(6, "converting")])
                    .collect(),
            ),
            frame("5 s", 5000, vec![layer(6, "done"), ready]),
        ],
    ))
}

/// The script of move `n`: the state it starts from and its frames.
#[must_use]
pub fn script(n: u8) -> Option<(EngineState, Vec<Frame>)> {
    match n {
        1 => wake_by_connection(),
        2 => fall_asleep(),
        3 => engine_wakes(),
        5 => pull_arrives(),
        6 => engine_sleeps(),
        7 => sleep_by_hand(),
        8 => wake_fails(),
        _ => None,
    }
}

/// Move `n` folded up to its frame `k`, seen at `now_ms`: the move began `t_ms` of that frame before `now_ms`.
/// Times in the events (a wake's, an engine's sleeping time, a notice's) are set from the start.
#[must_use]
pub fn at(n: u8, k: usize, now_ms: u64) -> Option<EngineState> {
    let (mut state, frames) = script(n)?;
    let start = now_ms.saturating_sub(frames.get(k)?.t_ms);
    let mut seq = state.next.map_or(0, |n| n.saturating_sub(1));
    for f in frames.iter().take(k + 1) {
        for mut e in f.events.clone() {
            seq += 1;
            let at_ms = start + f.t_ms;
            if let Some(m) = e.as_object_mut() {
                m.insert("seq".into(), json!(seq));
                m.insert("at_ms".into(), json!(at_ms));
                if let Some(left) = m.get("sleeps_at_ms").and_then(Value::as_u64) {
                    m.insert("sleeps_at_ms".into(), json!(start + left));
                }
                if let Some(idle) = m.get("idle_since_ms").and_then(Value::as_u64) {
                    m.insert("idle_since_ms".into(), json!(start + idle));
                }
                if m.get("since_ms").and_then(Value::as_u64) == Some(0) {
                    m.insert("since_ms".into(), json!(at_ms));
                }
            }
            if let Ok(event) = serde_json::from_value::<Event>(e) {
                state.apply(&event);
            }
        }
    }
    Some(state)
}

/// `move-N-K`: a shot's name for move N at frame K.
#[must_use]
pub fn named_frame(name: &str, now_ms: u64) -> Option<EngineState> {
    let rest = name.strip_prefix("move-")?;
    let (n, k) = rest.split_once('-')?;
    at(n.parse().ok()?, k.parse().ok()?, now_ms)
}

#[cfg(test)]
#[path = "moves_tests.rs"]
mod tests;
