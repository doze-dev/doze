use super::*;
use crate::container::tests::container;

fn ended(restart: RestartPolicy, code: i32) -> Container {
    let mut c = container("api", ContainerPhase::Exited);
    c.exit_code = Some(code);
    c.request.restart = restart;
    c
}

/// Every policy with a good and a bad end.
#[test]
fn only_a_policy_that_starts_it_again_makes_it_restarting() {
    let few = RestartPolicy::OnFailure { max_retries: 3 };
    let any = RestartPolicy::OnFailure { max_retries: 0 };
    for (policy, good, bad) in [
        (RestartPolicy::No, None, None),
        (
            RestartPolicy::Always,
            Some("restarting (0)"),
            Some("restarting (1)"),
        ),
        (
            RestartPolicy::UnlessStopped,
            Some("restarting (0)"),
            Some("restarting (1)"),
        ),
        (any, None, Some("restarting (1)")),
        // Three tries may be used up.
        (few, None, None),
    ] {
        assert_eq!(state(&ended(policy, 0)).as_deref(), good, "{policy:?}");
        assert_eq!(state(&ended(policy, 1)).as_deref(), bad, "{policy:?}");
    }
    let mut c = ended(few, 1);
    c.failures = 3;
    assert!(is(&c), "the engine says it keeps failing");
    // The first run and three tries: it is over.
    c.failures = 4;
    assert!(!is(&c));
    assert_eq!(
        note(&c, &Invocation::DZC).unwrap().plain(),
        "api failed 4 times in the last minute and is not started again. See why: dzc logs api"
    );
    assert_eq!(tries(&c), Some(3));
    assert_eq!(tries(&ended(few, 0)), None);
    assert_eq!(tries(&ended(any, 1)), None);
}

#[test]
fn one_that_was_stopped_or_runs_or_rests_is_not_restarting() {
    let mut c = ended(RestartPolicy::Always, 1);
    assert_eq!(crate::container::state(&c), "restarting");
    assert_eq!(crate::ending::state(&c), "restarting (1)");
    let nothing = crate::verbs::not_running(&c, &Invocation::DZC).unwrap();
    assert_eq!(nothing.fix.as_deref(), Some("dzc logs api"));
    c.stopped_by = Some("docker stop".into());
    assert!(!is(&c));
    c.stopped_by = None;
    c.told.rests = true;
    assert!(!is(&c));
    c.told.rests = false;
    c.phase = ContainerPhase::Running;
    assert!(!is(&c));
}

#[test]
fn it_is_listed_without_a_and_the_note_says_how_often_and_what_to_do() {
    let mut all = vec![ended(RestartPolicy::Always, 1), ended(RestartPolicy::No, 1)];
    let notice: NeedsYouView = serde_json::from_value(serde_json::json!({
        "code": "internal", "message": "api keeps exiting", "kind": "container-keeps-exiting",
        "subject": all[0].id.clone(), "details": {"times": "5", "exit_code": "1"},
    }))
    .unwrap();
    tell(&mut all, &[notice]);
    assert_eq!(
        note(&all[0], &Invocation::DZC).unwrap().plain(),
        "api failed 5 times in the last minute and is started again each time. See why: dzc logs api, or end it: dzc stop api"
    );
    assert!(note(&all[1], &Invocation::DZC).is_none());
    let (listed, hidden) = crate::container::listed(all.clone(), false);
    assert_eq!((listed.len(), hidden), (1, 1));
    tell(&mut all, &[]);
    assert_eq!(all[0].failures, 0);
}
