//! An instance's conditions (protocol minor 6) as the machine keeps them: the state table of where a unit's report is
//! recorded and where it is nothing, what the journal says, and that a report is idempotent: the same set twice
//! changes nothing and wakes no watcher. Conditions are never a state: no report moves `state`, and every way a
//! process goes takes its conditions with it.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_engine::lifecycle::Now;
use doze_engine::machine::{Decision, Effect, Machine, Unit};
use doze_engine::restart::{Policy, Restart};
use doze_engine::{Cause, State};
use doze_module_proto::msg::health::Condition;
use std::time::Duration;

fn machine() -> Machine {
    Machine::new(["api".to_string()], "doze.hcl", None)
}

fn unit() -> Unit {
    Unit {
        pids: vec![1],
        backend: "127.0.0.1:1".into(),
        restart: Some(Restart {
            policy: Policy::OnFailure,
            backoff: Duration::from_secs(3600),
            max_retries: 5,
        }),
        supervised: true,
        always_on: false,
        idle_after: None,
    }
}

fn start(m: &mut Machine) -> u64 {
    match m.wake("api", Cause::Command).0 {
        Decision::Start(b) => b,
        d => panic!("not a start: {d:?}"),
    }
}

/// A started, registered unit: its generation; `ready` also finishes the start.
fn running(m: &mut Machine, ready: bool) -> u64 {
    let boot = start(m);
    let (generation, ok, _) = m.register("api", boot, unit(), Now::current());
    assert!(ok);
    if ready {
        let _ = m.boot_done("api", boot, Duration::ZERO, Now::current());
    }
    generation
}

fn offline() -> Condition {
    Condition::bad("partition_offline", "2 partitions are offline")
}

fn large() -> Condition {
    Condition::warn("data_large", "data passed 20 GB")
}

fn journal(fx: &[Effect]) -> Vec<String> {
    fx.iter()
        .filter_map(|f| match f {
            Effect::Journal(e) if e.kind.as_str() == "health" => Some(e.detail.clone()),
            _ => None,
        })
        .collect()
}

fn conditions(m: &Machine) -> Vec<Condition> {
    m.table().get("api", Now::current()).unwrap().conditions
}

/// Each phase a report can arrive in, whether it is recorded, and the state it leaves (unchanged by the report).
#[test]
fn a_report_is_recorded_only_from_the_unit_running_now() {
    type Setup = fn(&mut Machine) -> u64;
    let table: [(&str, Setup, bool, State); 7] = [
        ("never started", |_| 1, false, State::Reaped),
        (
            "starting, not yet registered",
            |m| {
                start(m);
                1
            },
            false,
            State::Booting,
        ),
        (
            "registered, not yet ready",
            |m| running(m, false),
            true,
            State::Idle,
        ),
        ("ready", |m| running(m, true), true, State::Idle),
        (
            "being stopped",
            |m| {
                let g = running(m, true);
                let _ = m.stop("api", Cause::Command).unwrap();
                g
            },
            false,
            State::Idle,
        ),
        (
            "crashed, restart pending",
            |m| {
                let g = running(m, true);
                let _ = m.exited("api", g, false, "exited with status 1", Now::current());
                g
            },
            false,
            State::Crashing,
        ),
        (
            "an earlier unit, after a new start",
            |m| {
                let g = running(m, true);
                let _ = m.exited("api", g, false, "exited with status 1", Now::current());
                let _ = running(m, true);
                g
            },
            false,
            State::Idle,
        ),
    ];
    for (case, setup, recorded, state) in table {
        let mut m = machine();
        let generation = setup(&mut m);
        let fx = m.report("api", generation, "broker", vec![offline()]);
        let api = m.table().get("api", Now::current()).unwrap();
        assert_eq!(api.state, state, "{case}: a report is not a state");
        if recorded {
            assert_eq!(api.conditions, vec![offline()], "{case}");
            assert_eq!(journal(&fx), ["bad: 2 partitions are offline"], "{case}");
        } else {
            assert!(api.conditions.is_empty(), "{case}");
            assert!(fx.is_empty(), "{case}: {fx:?}");
        }
    }
}

#[test]
fn the_same_report_again_changes_nothing_and_wakes_no_watcher() {
    let mut m = machine();
    let g = running(&mut m, true);
    let _ = m.table_mut().take_transitions(Now::current());
    let fx = m.report("api", g, "broker", vec![offline(), large()]);
    assert_eq!(
        journal(&fx),
        ["bad: 2 partitions are offline", "warn: data passed 20 GB"]
    );
    assert_eq!(m.table_mut().take_transitions(Now::current()).len(), 1);
    let version = m.table().version();
    for _ in 0..3 {
        assert!(
            m.report("api", g, "broker", vec![offline(), large()])
                .is_empty()
        );
    }
    assert_eq!(m.table().version(), version, "no version moved");
    assert!(m.table_mut().take_transitions(Now::current()).is_empty());
    // An empty report from a process that never reported is nothing too.
    assert!(m.report("api", g, "other", vec![]).is_empty());
    assert_eq!(m.table().version(), version);
}

#[test]
fn a_change_journals_what_moved_and_clearing_says_so() {
    let mut m = machine();
    let g = running(&mut m, true);
    let _ = m.report("api", g, "broker", vec![offline(), large()]);
    let worse = Condition::bad("data_large", "data passed 40 GB");
    let fx = m.report("api", g, "broker", vec![worse.clone()]);
    assert_eq!(
        journal(&fx),
        [
            "bad: data passed 40 GB",
            "cleared: 2 partitions are offline"
        ]
    );
    // A detail alone is not worth a journal line, but is kept.
    let fx = m.report("api", g, "broker", vec![worse.clone().detail("orders")]);
    assert!(journal(&fx).is_empty());
    assert_eq!(conditions(&m)[0].detail, "orders");
    let fx = m.report("api", g, "broker", vec![]);
    assert_eq!(journal(&fx), ["cleared: data passed 40 GB"]);
    assert!(conditions(&m).is_empty());
    assert_eq!(m.table().worst("api"), None);
}

#[test]
fn several_processes_add_up_worst_first_each_clearing_its_own() {
    let mut m = machine();
    let g = running(&mut m, true);
    let _ = m.report("api", g, "web", vec![large()]);
    let _ = m.report("api", g, "broker", vec![offline()]);
    assert_eq!(conditions(&m), vec![offline(), large()]);
    assert_eq!(
        m.table().worst("api"),
        Some(doze_module_proto::msg::health::Level::Bad)
    );
    let fx = m.report("api", g, "broker", vec![]);
    assert_eq!(journal(&fx), ["cleared: 2 partitions are offline"]);
    assert_eq!(conditions(&m), vec![large()]);
}

/// Every way the process goes takes its conditions, with no journal line of their own; a report after that is
/// nothing.
#[test]
fn a_stop_a_crash_and_a_new_start_clear_them() {
    type Go = fn(&mut Machine, u64);
    let ways: [(&str, Go); 4] = [
        ("stopped", |m, g| {
            let _ = m.stop("api", Cause::Command).unwrap();
            let _ = m.unit_gone("api", g, Now::current());
        }),
        ("crashed", |m, g| {
            let _ = m.exited("api", g, false, "exited with status 1", Now::current());
        }),
        ("exited 0", |m, g| {
            let _ = m.exited("api", g, true, "exited with status 0", Now::current());
        }),
        ("shut down", |m, g| {
            let _ = m.shutdown();
            let _ = m.unit_gone("api", g, Now::current());
        }),
    ];
    for (case, go) in ways {
        let mut m = machine();
        let g = running(&mut m, true);
        let _ = m.report("api", g, "broker", vec![offline()]);
        go(&mut m, g);
        assert!(conditions(&m).is_empty(), "{case}");
        assert!(
            m.report("api", g, "broker", vec![offline()]).is_empty(),
            "{case}"
        );
        assert!(
            conditions(&m).is_empty(),
            "{case}: a late frame brings nothing back"
        );
    }
}
