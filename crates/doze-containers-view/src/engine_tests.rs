#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::docker::tests::docker;
use doze_containers_proto::control::{NeedsYouView, WakeView};
use doze_containers_proto::{ErrorCode, Fault};
use std::collections::BTreeMap;

const NOW: u64 = 1_796_374_800_000;

fn engine(vm: VmPhase) -> EngineView {
    EngineView {
        seq: None,
        vm,
        step: None,
        problem: None,
        footprint_bytes: 0,
        running: 0,
        sleeps_at_ms: None,
        version: "0.1.0".into(),
        wakes_in_ms: Some(410),
        warm_bytes: None,
        last_reclaim: None,
        since_ms: None,
        last_wake: None,
        needs_you: Vec::new(),
        daemon_bytes: None,
        connect_wakes_in_ms: None,
        warm_secs: None,
        slept_because: None,
    }
}

fn awake() -> EngineView {
    EngineView {
        footprint_bytes: 212 << 20,
        warm_bytes: Some(140 << 20),
        running: 1,
        since_ms: Some(NOW - 12_000),
        ..engine(VmPhase::Awake)
    }
}

fn said(s: &Status<'_>) -> Vec<String> {
    status(s)
        .iter()
        .map(|(k, l)| format!("{k:<8} {}", l.plain()))
        .collect()
}

/// Board cli-04: status after a cold wake, line by line.
#[test]
fn status_after_a_cold_wake() {
    let v = awake();
    let disk = DiskView {
        images_bytes: 192 << 20,
        ..DiskView::default()
    };
    let mut d = docker();
    d.env_host = Some(d.host.clone());
    let last = WakeView {
        at_ms: NOW - 12_000,
        cause: "early, for docker: POST /containers/create".into(),
        took_ms: 431,
        stages: vec![
            ("boot".into(), 210),
            ("agent".into(), 120),
            ("mounts".into(), 101),
        ],
        client: None,
    };
    let s = Status {
        view: &v,
        now_ms: NOW,
        disk: Some(&disk),
        docker: Some(&d),
        last: wake::latest(Some(&last), &[]),
        containers: &[],
        os: Os::Mac,
        inv: &Invocation::DZC,
    };
    assert_eq!(
        said(&s),
        [
            "engine   ● awake 12s · VM 212 MB (warm 140 MB) · 1 running",
            "wakes    usually 0.4 s on this Mac",
            "last     woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101",
            "disk     192 MB in use · 0 B reclaimable",
            "docker   this shell → doze · default socket free",
            "version  0.1.0",
        ]
    );
    assert_eq!(status_next(Some(&d)), None);
}

/// Board cli-06: the engine line through a wake.
#[test]
fn the_engine_line_through_a_wake() {
    let asleep = EngineView {
        since_ms: Some(NOW - (3 * 3600 + 12 * 60) * 1000),
        daemon_bytes: Some(8_283_750),
        ..engine(VmPhase::Asleep)
    };
    assert_eq!(
        line(&asleep, NOW).plain(),
        "· asleep 3h12m · 7.9 MB · 0 running"
    );
    for step in ["boot", "agent", "mounts"] {
        let waking = EngineView {
            step: Some(step.into()),
            since_ms: Some(NOW),
            ..engine(VmPhase::Waking)
        };
        assert_eq!(line(&waking, NOW).plain(), format!("◌ waking 0s ({step})"));
    }
    let up = EngineView {
        footprint_bytes: 196 << 20,
        since_ms: Some(NOW),
        ..awake()
    };
    assert_eq!(
        line(&up, NOW).plain(),
        "● awake 0s · VM 196 MB (warm 140 MB) · 1 running"
    );
    let counting = EngineView {
        sleeps_at_ms: Some(NOW + 180_000),
        ..awake()
    };
    assert!(
        line(&counting, NOW)
            .plain()
            .ends_with("· 1 running · sleeps in 3m")
    );
    // On Linux there is no VM to weigh: awake, and what runs.
    let linux = EngineView {
        running: 2,
        since_ms: Some(NOW - 7_200_000),
        ..engine(VmPhase::Awake)
    };
    assert_eq!(line(&linux, NOW).plain(), "● awake 2h · 2 running");
    assert_eq!(state(VmPhase::Asleep).0[0].tone, Tone::Dim);
    assert_eq!(state(VmPhase::Awake).0[0].tone, Tone::Good);
}

/// Board cli-14: an engine that cannot wake says the step, the reason, the fix and where the log is.
#[test]
fn a_failed_engine_says_why_and_what_to_do() {
    let v = EngineView {
        step: Some("boot".into()),
        problem: Some(Fault {
            code: ErrorCode::WakeFailed,
            message: "the data folder is not on an APFS disk\n~/.doze/containers/data is on \"Backup\" (exFAT); the engine needs APFS for its disk file".into(),
            hint: Some("move it: dzc stop, move the folder, start again".into()),
            exit_code: None,
        }),
        ..engine(VmPhase::Failed)
    };
    let s = Status {
        view: &v,
        now_ms: NOW,
        disk: None,
        docker: None,
        last: None,
        containers: &[],
        os: Os::Mac,
        inv: &Invocation::DZC,
    };
    assert_eq!(
        said(&s),
        [
            "engine   ✗ failed at boot · the data folder is not on an APFS disk",
            "         ~/.doze/containers/data is on \"Backup\" (exFAT); the engine needs APFS for its disk file",
            "fix      move it: dzc stop, move the folder, start again",
            "log      dzc engine logs -n 40",
        ]
    );
}

/// The engine drops `step` from a failed view; the step is then the standing wake-failed notice's (its facts),
/// and a notice taken back, or one of another kind, says nothing.
#[test]
fn a_failed_wakes_step_is_read_from_the_notice_when_the_view_has_none() {
    let notice = |kind: &str, step: &str, cleared: bool| NeedsYouView {
        fault: Fault::new(
            ErrorCode::WakeFailed,
            "The containers engine could not wake, at boot: no kernel",
        ),
        kind: kind.into(),
        subject: String::new(),
        cleared,
        since_ms: NOW,
        details: BTreeMap::from([("step".to_owned(), step.to_owned())]),
    };
    let failed = |needs_you: Vec<NeedsYouView>| EngineView {
        problem: Some(Fault::new(ErrorCode::WakeFailed, "no kernel")),
        needs_you,
        ..engine(VmPhase::Failed)
    };
    let v = failed(vec![notice("wake-failed", "boot", false)]);
    assert_eq!(failed_step(&v), Some("boot"));
    assert_eq!(line(&v, NOW).plain(), "✗ failed at boot · no kernel");
    // The view's own word wins while the engine keeps one.
    let own = EngineView {
        step: Some("agent".into()),
        ..v.clone()
    };
    assert_eq!(failed_step(&own), Some("agent"));
    for none in [
        failed(vec![]),
        failed(vec![notice("wake-failed", "boot", true)]),
        failed(vec![notice("pull-failed", "boot", false)]),
        failed(vec![notice("wake-failed", "", false)]),
    ] {
        assert_eq!(failed_step(&none), None);
        assert_eq!(line(&none, NOW).plain(), "✗ failed · no kernel");
    }
    // Only a failed engine has a failed step.
    let awake = EngineView {
        vm: VmPhase::Awake,
        ..v
    };
    assert_eq!(failed_step(&awake), None);
}

/// Board cli-09: sleep and stop ask first, and refuse with the flag named when there is no one to ask.
#[test]
fn sleep_and_stop_ask_before_stopping_containers() {
    let awake = ["happy_kare".to_owned(), "shop-web-1".to_owned()];
    let (lines, question) = stop_ask(StopVerb::Sleep, &awake);
    assert_eq!(
        lines.iter().map(Line::plain).collect::<Vec<_>>(),
        [
            "2 containers are awake: happy_kare, shop-web-1",
            "Sleeping the engine stops them. Volumes and images stay.",
        ]
    );
    assert_eq!(question, "Sleep anyway?");
    let p = containers_awake(StopVerb::Sleep, 2, &Invocation::DZC);
    assert_eq!(
        (p.code.id, p.code.exit, p.message.as_str(), p.fix.as_deref()),
        (
            "DZ0714",
            9,
            "2 containers are awake; sleeping the engine would stop them",
            Some("dzc sleep --force")
        )
    );
    // Board cli-15: one container, stop.
    let p = containers_awake(StopVerb::Stop, 1, &Invocation::DZC);
    assert_eq!(
        (p.message.as_str(), p.fix.as_deref()),
        (
            "1 container is awake; stopping the engine would stop it",
            Some("dzc engine stop --force")
        )
    );
    let (lines, question) = stop_ask(StopVerb::Stop, &awake[..1]);
    assert_eq!(
        lines[1].plain(),
        "Stopping the engine stops it. Volumes and images stay."
    );
    assert_eq!(question, "Stop anyway?");
    assert_eq!(
        containers_awake(StopVerb::Stop, 2, &Invocation::DOZE)
            .fix
            .as_deref(),
        Some("doze containers engine stop --force")
    );
}

#[test]
fn a_verb_says_what_it_did() {
    let v = awake();
    assert_eq!(
        did_line(&v, Did::Woke, Some(431), &[]).plain(),
        "● the engine woke in 0.4 s"
    );
    let asleep = engine(VmPhase::Asleep);
    assert_eq!(
        did_line(&asleep, Did::Stopped, None, &["a".into(), "b".into()]).plain(),
        "· the engine stopped (it starts again when a container needs it) · stopped a, b"
    );
    assert_eq!(
        waking_notice(Some(410), Os::Mac),
        "◌ Waking containers (usually 0.4 s on this Mac)…"
    );
    assert_eq!(
        went_away("the connection closed", &Invocation::DZC)
            .fix
            .as_deref(),
        Some("dzc status -w   (connecting starts an activated engine again)")
    );
    let mut none = docker();
    none.cli = None;
    none.install_cli = Some("brew install docker".into());
    assert_eq!(
        status_next(Some(&none)).unwrap().plain(),
        "Next: brew install docker        (there is no docker on your PATH)"
    );
}
