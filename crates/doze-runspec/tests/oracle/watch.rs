//! Cases watched over time through `docker events`: restarts and health checks, replayed through the state machines.

use std::time::Duration;

use doze_runspec::{Exit, Health, HealthEvent, ProbeResult, RestartDecision, RestartState};
use serde_json::Value;

use super::{Ours, Report, text};

fn events(case: &Value) -> Vec<(String, Duration, i32)> {
    let list = case["events"].as_array().unwrap();
    list.iter()
        .map(|event| {
            let code = text(&event["exit_code"]).parse().unwrap_or(0);
            let at = Duration::from_nanos(event["time_nano"].as_u64().unwrap());
            (text(&event["action"]).to_owned(), at, code)
        })
        .collect()
}

/// Every exit Docker saw is given to the restart state machine; its answer must be what Docker then did, and the
/// wait before the next start must be the back-off: the events are stamped a little after the exit and the start
/// takes a little, so from a fifth under the delay to 400 ms over it counts as on time.
pub(crate) fn restarts(case: &Value, ours: &Ours, report: &mut Report) {
    let events = events(case);
    let mut state = RestartState::new();
    let mut started = Duration::ZERO;
    let mut last = RestartDecision::StayStopped;
    let mut dies = 0;
    for (at, (action, time, code)) in events.iter().enumerate() {
        match action.as_str() {
            "start" => started = *time,
            "die" => {
                dies += 1;
                let exit = Exit {
                    code: *code,
                    ran_for: time.saturating_sub(started),
                    user_stopped: false,
                };
                last = state.on_exit(ours.request.restart, exit);
                let next_start = events[at + 1..].iter().find(|(a, _, _)| a == "start");
                if let (Some((_, next, _)), RestartDecision::RestartAfter(delay)) =
                    (next_start, last)
                {
                    let gap = next.saturating_sub(*time);
                    let in_time =
                        gap >= delay.mul_f64(0.8) && gap <= delay + Duration::from_millis(400);
                    let shown = if in_time { delay } else { gap };
                    report.same(&format!("restart.delay[{dies}]"), &shown, &delay);
                }
            }
            _ => {}
        }
    }
    let status = text(&case["inspect"]["State"]["Status"]);
    report.same(
        "restart.stays_stopped",
        &(status == "exited"),
        &(last == RestartDecision::StayStopped),
    );
    let count = u32::try_from(case["inspect"]["RestartCount"].as_u64().unwrap()).unwrap();
    report.same("restart.count", &count, &state.restarts());
}

/// Every probe Docker ran is given to the health state machine; the status events and the final state must agree.
pub(crate) fn health(case: &Value, ours: &Ours, report: &mut Report) {
    let events = events(case);
    let config = ours.spec.health.clone().unwrap();
    let started = events.iter().find(|(a, _, _)| a == "start").unwrap().1;
    let mut health = Health::new(config, started);
    let (mut docker_said, mut we_said) = (Vec::new(), Vec::new());
    let (mut probe_start, mut last_end, mut probes) = (started, started, 0);
    for (action, time, code) in &events {
        if action.starts_with("exec_create") {
            probes += 1;
            report.same(
                "health.exec_create",
                action,
                &health.probe_started()[0].action(),
            );
            // Docker's ticker fires on the interval; a probe's own run time and the engine's reaction add a little.
            let wait = time.saturating_sub(last_end);
            let due = health.next_probe_in(last_end);
            let on_time = wait + Duration::from_millis(100) >= due
                && wait <= due + Duration::from_millis(300);
            {
                report.same(
                    &format!("health.interval[{probes}]"),
                    &(if on_time { due } else { wait }),
                    &due,
                );
            }
            probe_start = *time;
        } else if action == "exec_die" {
            let result = ProbeResult::finished(probe_start, *time, *code, b"");
            for event in health.probe_finished(result) {
                if matches!(event, HealthEvent::Status(_)) {
                    we_said.push(event.action());
                }
            }
            last_end = *time;
        } else if action.starts_with("health_status") {
            docker_said.push(action.clone());
        }
    }
    report.same("health.status_events", &docker_said, &we_said);
    let recorded = &case["health"];
    report.same(
        "health.status",
        text(&recorded["Status"]),
        health.status().as_str(),
    );
    report.same(
        "health.failing_streak",
        &recorded["FailingStreak"].as_u64().unwrap(),
        &u64::from(health.failing_streak()),
    );
    let codes = |log: Vec<i64>| log;
    let docker_log = recorded["Log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["ExitCode"].as_i64().unwrap())
        .collect();
    let our_log = health
        .log()
        .iter()
        .map(|l| i64::from(l.exit_code))
        .collect();
    report.same("health.log", &codes(docker_log), &codes(our_log));
}
