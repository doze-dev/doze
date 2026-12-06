#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::container;
use doze_containers_proto::control::ContainerPhase;

const DZC: Invocation = Invocation::DZC;
const NOW: u64 = 10_000_000;

fn wake(cause: &str, took_ms: u64, at_ms: u64) -> WakeView {
    WakeView {
        cause: cause.into(),
        took_ms,
        stages: vec![
            ("boot".into(), 210),
            ("agent".into(), 120),
            ("mounts".into(), 101),
        ],
        at_ms,
    }
}

fn pg() -> ContainerView {
    let mut pg = container("pg", ContainerPhase::Running);
    pg.id = "1a2b3c4d5e6f00000000".into();
    pg.sleep = Sleep::After(300);
    pg
}

fn said(vm: Option<&WakeView>, all: &[ContainerView], stages: bool) -> String {
    line(&latest(vm, all).unwrap(), all, &DZC, stages).plain()
}

/// Board cli-04: a wake of the VM alone says how long and where the time went.
#[test]
fn a_cold_wake_by_docker_run_says_how_long_and_where_the_time_went() {
    let w = wake("early, for docker: POST /containers/create", 431, NOW);
    assert_eq!(
        said(Some(&w), &[], true),
        "woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101"
    );
    assert_eq!(said(Some(&w), &[], false), "woke in 431 ms for docker run");
}

/// The owner's rule (2026-12-07, "we do not cheat"): the whole wait the person had, then its parts; one figure
/// for one event wherever it is shown. Boards cli-08 and cli-04.
#[test]
fn a_container_woken_while_the_engine_slept_says_the_whole_wait_and_its_parts() {
    let mut c = pg();
    // The engine was ready 271 ms before the container's process ran; the connection waited 702 ms in all.
    c.last_wake = Some(wake("published port 5432", 702, NOW));
    let vm = wake("published port 5432 of 1a2b3c4d5e6f", 431, NOW - 271);
    let all = [c];
    let shown = latest(Some(&vm), &all).unwrap();
    assert_eq!(
        (shown.engine_ms, shown.container_ms()),
        (Some(431), Some(271))
    );
    for stages in [true, false] {
        assert_eq!(
            said(Some(&vm), &all, stages),
            "woke in 702 ms for a connection to :5432 · engine 431 ms, pg 271 ms"
        );
    }
    assert_eq!(
        sleeps_again(&shown, &all).as_deref(),
        Some("sleeps again after 5m idle")
    );
}

/// With the engine already awake there is one part, and no breakdown.
#[test]
fn a_container_woken_with_the_engine_awake_says_one_figure() {
    let mut c = pg();
    c.last_wake = Some(wake("published port 5432", 271, NOW));
    let all = [c];
    assert_eq!(
        said(None, &all, true),
        "woke in 271 ms for a connection to :5432"
    );
    // The VM's last wake was for something else, an hour before: not this event, so not a part of it.
    let earlier = wake("control: engine.wake", 431, NOW - 3_600_000);
    assert_eq!(
        said(Some(&earlier), &all, true),
        "woke in 271 ms for a connection to :5432"
    );
    // Nor is a VM wake that names this container but ended before this wait began (its wake of yesterday).
    let before = wake("published port 5432 of 1a2b3c4d5e6f", 431, NOW - 272);
    assert!(!same_event(
        &before,
        all[0].last_wake.as_ref().unwrap(),
        &all[0]
    ));
    assert_eq!(latest(Some(&before), &all).unwrap().engine_ms, None);
    // Nor one that names another container.
    let other = wake("published port 6379 of ffffffffffff", 431, NOW - 100);
    assert_eq!(latest(Some(&other), &all).unwrap().engine_ms, None);
}

/// The engine's causes of a container's own wake (doze-containers #7), in a person's words. An exec says what
/// it was: a shell with a terminal, or a command (a health check must not read as a person).
#[test]
fn a_containers_own_wake_reads_as_what_was_done() {
    let pg = pg();
    let said = |c: &str| cause(c, Some(&pg), &[], &DZC);
    assert_eq!(said("published port 5432"), "a connection to :5432");
    assert_eq!(said("published port 5353/udp"), "a datagram to :5353/udp");
    assert_eq!(said("exec tty"), "a shell opened in it");
    assert_eq!(said("exec"), "a command run inside it (docker exec)");
    assert_eq!(said("start"), "docker start pg");
    assert_eq!(said("attach"), "docker attach pg");
    let mut woken = pg.clone();
    woken.last_wake = Some(wake("exec tty", 80, NOW));
    assert_eq!(
        self::said(None, &[woken], true),
        "woke in 80 ms for a shell opened in it"
    );
}

/// The VM's wake names the container after the same words (` of <id>`), in the engine's old form too.
#[test]
fn the_vms_wake_names_the_container_it_was_for() {
    let all = [pg()];
    let said = |c: &str| cause(c, None, &all, &DZC);
    assert_eq!(said("start of 1a2b3c4d5e6f"), "docker start pg");
    assert_eq!(
        said("published port 5432 of 1a2b3c4d5e6f"),
        "a connection to :5432"
    );
    assert_eq!(
        said("a connection to published port 5432 of 1a2b3c4d5e6f"),
        "a connection to :5432"
    );
    assert_eq!(said("exec tty of 1a2b3c4d5e6f"), "a shell opened in it");
    assert_eq!(
        said("docker: POST /containers/1a2b3c4d5e6f/start"),
        "docker start pg"
    );
    assert_eq!(
        said("start of 0123456789abcdef"),
        "docker start 0123456789ab"
    );
    let d = Invocation::DOZE;
    assert_eq!(
        cause("control: engine.wake", None, &[], &d),
        "doze containers wake"
    );
    assert_eq!(cause("control: engine.wake", None, &[], &DZC), "dzc wake");
    assert_eq!(
        cause("docker: GET /images/json", None, &[], &d),
        "docker (GET /images/json)"
    );
    assert_eq!(cause("files of abc", None, &[], &d), "files");
}

#[test]
fn the_freshest_wake_is_the_one_shown_and_it_goes_stale_after_a_minute() {
    let mut a = pg();
    a.last_wake = Some(wake("published port 5432", 702, NOW));
    let all = [a];
    // A later wake of the VM alone is the one shown.
    let vm_after = wake("control: engine.wake", 431, NOW + 1_000_000);
    let shown = latest(Some(&vm_after), &all).unwrap();
    assert_eq!((shown.wake.took_ms, shown.woken.is_none()), (431, true));
    assert!(latest(None, &[]).is_none());
    assert!(fresh(shown.wake, NOW + 1_060_000) && !fresh(shown.wake, NOW + 1_060_001));
    let kind = EventKind::Wake {
        cause: "exec".into(),
        took_ms: 9,
        stages: Vec::new(),
        container: Some("pg".into()),
    };
    let (seen, who) = of_event(&kind, 77).unwrap();
    assert_eq!(
        (seen.at_ms, seen.took_ms, who.as_deref()),
        (77, 9, Some("pg"))
    );
    assert!(of_event(&EventKind::ContainerRemoved { id: "x".into() }, 1).is_none());
}
