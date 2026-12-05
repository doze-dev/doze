//! The restart and health state machines only ever move the way Moby's do, whatever happens to the container.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::time::Duration;

use doze_runspec::{
    Exit, Health, HealthConfig, HealthEvent, HealthStatus, MAX_LOG_ENTRIES, ProbeResult,
    RestartDecision, RestartPolicy, RestartState,
};
use proptest::prelude::*;

proptest! {
    #[test]
    fn restart_backoff_stays_in_bounds(
        policy in prop_oneof![
            Just(RestartPolicy::No),
            Just(RestartPolicy::Always),
            Just(RestartPolicy::UnlessStopped),
            (0u32..5).prop_map(|max_retries| RestartPolicy::OnFailure { max_retries }),
        ],
        exits in prop::collection::vec((-1i32..3, 0u64..20, prop::bool::weighted(0.1)), 1..40),
    ) {
        let mut state = RestartState::new();
        let mut last_delay = Duration::ZERO;
        for (code, secs, user_stopped) in exits {
            let before = state.restarts();
            if secs >= 10 {
                // A long run resets the back-off whatever is decided next.
                last_delay = Duration::ZERO;
            }
            let exit = Exit { code, ran_for: Duration::from_secs(secs), user_stopped };
            match state.on_exit(policy, exit) {
                RestartDecision::RestartAfter(delay) => {
                    prop_assert!(!user_stopped && policy != RestartPolicy::No);
                    prop_assert!(delay >= Duration::from_millis(100) && delay <= Duration::from_secs(60));
                    if secs >= 10 {
                        prop_assert_eq!(delay, Duration::from_millis(100));
                    }
                    prop_assert!(delay >= last_delay, "{delay:?} after {last_delay:?}");
                    if let RestartPolicy::OnFailure { max_retries } = policy {
                        prop_assert!(code != 0);
                        prop_assert!(max_retries == 0 || state.restarts() <= max_retries);
                    }
                    prop_assert_eq!(state.restarts(), before + 1);
                    last_delay = delay;
                }
                RestartDecision::StayStopped => prop_assert_eq!(state.restarts(), before),
            }
        }
    }

    #[test]
    fn health_only_moves_legally(
        retries in 1u32..5,
        start_period in 0u64..100,
        probes in prop::collection::vec((0i32..3, 1u64..40, prop::collection::vec(any::<u8>(), 0..20)), 1..40),
    ) {
        let config = HealthConfig {
            argv: vec!["true".to_owned()],
            interval: Duration::from_secs(30),
            timeout: Duration::from_secs(30),
            start_period: Duration::from_secs(start_period),
            start_interval: Duration::from_secs(5),
            retries,
        };
        let mut health = Health::new(config, Duration::from_secs(1000));
        let mut now = Duration::from_secs(1000);
        for (exit_code, gap, output) in probes {
            let wait = health.next_probe_in(now);
            prop_assert!(wait == Duration::from_secs(5) || wait == Duration::from_secs(30));
            now += Duration::from_secs(gap);
            let (before, streak) = (health.status(), health.failing_streak());
            let events = health.probe_finished(ProbeResult::finished(now, now, exit_code, &output));
            let after = health.status();
            prop_assert!(after != HealthStatus::Starting || before == HealthStatus::Starting);
            prop_assert_eq!(&events[0], &HealthEvent::ExecDie(exit_code));
            let announced: Vec<HealthEvent> = events
                .iter()
                .filter(|e| matches!(e, HealthEvent::Status(_)))
                .cloned()
                .collect();
            if before == after {
                prop_assert!(announced.is_empty());
            } else {
                prop_assert_eq!(announced, vec![HealthEvent::Status(after)]);
            }
            if exit_code == 0 {
                prop_assert_eq!((after, health.failing_streak()), (HealthStatus::Healthy, 0));
            } else {
                prop_assert!(health.failing_streak() >= streak && health.failing_streak() <= streak + 1);
                prop_assert!(after != HealthStatus::Healthy || before == HealthStatus::Healthy);
                prop_assert_eq!(after == HealthStatus::Unhealthy, health.failing_streak() >= retries);
            }
            prop_assert!(health.log().len() <= MAX_LOG_ENTRIES);
            prop_assert_eq!(health.log().last().unwrap().start, now);
        }
    }
}
