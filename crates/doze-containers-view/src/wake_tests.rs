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
        client: None,
    }
}

fn pg() -> Container {
    let mut pg = container("pg", ContainerPhase::Running);
    pg.id = "1a2b3c4d5e6f00000000".into();
    pg.sleep = Sleep::After(300);
    pg
}

fn said(vm: Option<&WakeView>, all: &[Container], stages: bool) -> String {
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

/// A container's wake as the engine sends it when the VM slept too (doze-containers #15): `engine`, the VM's
/// own stages, `container`, the start's own stages; `took_ms` the whole wait.
fn cold(cause: &str, at_ms: u64) -> WakeView {
    WakeView {
        cause: cause.into(),
        took_ms: 702,
        stages: vec![
            ("engine".into(), 431),
            ("helper started, sockets bound".into(), 31),
            ("kernel booted, agent ready".into(), 395),
            ("clock set, agent's list reconciled".into(), 5),
            ("container".into(), 271),
            ("process started".into(), 271),
        ],
        at_ms,
        client: None,
    }
}

/// The owner's rule (2026-12-07, "we do not cheat"): the whole wait the person had, then its parts; one figure
/// for one event wherever it is shown. Boards cli-08 and cli-04. The parts are the stages the engine names
/// `engine` and `container`; the finer ones between them are not said.
#[test]
fn a_container_woken_while_the_engine_slept_says_the_whole_wait_and_its_parts() {
    let mut c = pg();
    c.last_wake = Some(cold("published port 5432", NOW));
    // The engine keeps the same wait, its cause naming the container.
    let vm = cold("published port 5432 of 1a2b3c4d5e6f", NOW);
    let all = [c];
    let shown = latest(Some(&vm), &all).unwrap();
    assert_eq!(
        (shown.engine_ms(), shown.container_ms()),
        (Some(431), Some(271))
    );
    assert!(
        shown.woken.is_some(),
        "the container's own is the one taken"
    );
    let want = "woke in 702 ms for a connection to :5432 · engine 431 ms, pg 271 ms";
    for stages in [true, false] {
        assert_eq!(said(Some(&vm), &all, stages), want);
        // The engine's kept wake alone reads the same: the container is found by the id its cause names.
        assert_eq!(line(&of_vm(&vm), &all, &DZC, stages).plain(), want);
    }
    // With the container gone from the list, its id stands in for its name.
    assert_eq!(
        line(&of_vm(&vm), &[], &DZC, true).plain(),
        "woke in 702 ms for a connection to :5432 · engine 431 ms, 1a2b3c4d5e6f 271 ms"
    );
    assert_eq!(
        sleeps_again(&shown, &all).as_deref(),
        Some("sleeps again after 5m idle")
    );
}

/// With the engine already awake there is no `engine` stage: one figure, no breakdown, and the start's own
/// stages are not said.
#[test]
fn a_container_woken_with_the_engine_awake_says_one_figure() {
    let mut c = pg();
    c.last_wake = Some(WakeView {
        cause: "published port 5432".into(),
        took_ms: 271,
        stages: vec![("container".into(), 271), ("process started".into(), 271)],
        at_ms: NOW,
        client: None,
    });
    let all = [c];
    assert_eq!(
        said(None, &all, true),
        "woke in 271 ms for a connection to :5432"
    );
    // The engine's last wake is an older one of its own: it is not part of this wait, and not the one shown.
    let earlier = wake("control: engine.wake", 431, NOW - 3_600_000);
    assert_eq!(
        said(Some(&earlier), &all, true),
        "woke in 271 ms for a connection to :5432"
    );
    assert_eq!(latest(Some(&earlier), &all).unwrap().engine_ms(), None);
}

/// The VM's own stages are said by the three words `status -w` shows while it wakes; the engine names them by
/// what was done.
#[test]
fn the_vms_stages_read_by_their_short_words() {
    let w = WakeView {
        cause: "docker: POST /containers/create".into(),
        took_ms: 431,
        stages: vec![
            ("helper started, sockets bound".into(), 31),
            ("kernel booted, agent ready".into(), 395),
            ("clock set, agent's list reconciled".into(), 5),
        ],
        at_ms: NOW,
        client: None,
    };
    assert_eq!(
        said(Some(&w), &[], true),
        "woke in 431 ms for docker run · boot 31 · agent 395 · mounts 5"
    );
    assert_eq!(step_word("something new"), "something new");
    assert_eq!((ENGINE_STAGE, CONTAINER_STAGE), ("engine", "container"));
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
    // The same instant (the engine keeps a container's cold wake as its own): the container's is taken.
    let same = wake("published port 5432 of 1a2b3c4d5e6f", 702, NOW);
    assert!(latest(Some(&same), &all).unwrap().woken.is_some());
    assert!(latest(None, &[]).is_none());
    assert!(fresh(shown.wake, NOW + 1_060_000) && !fresh(shown.wake, NOW + 1_060_001));
    let kind = EventKind::Wake {
        cause: "exec".into(),
        took_ms: 9,
        stages: Vec::new(),
        container: Some("pg".into()),
        client: None,
    };
    let (seen, who) = of_event(&kind, 77).unwrap();
    assert_eq!(
        (seen.at_ms, seen.took_ms, who.as_deref()),
        (77, 9, Some("pg"))
    );
    assert!(of_event(&EventKind::ContainerRemoved { id: "x".into() }, 1).is_none());
}

/// A wake a control client asked for is said by that client: the live view's `w` is not the command line's.
#[test]
fn a_wake_is_said_by_the_client_that_asked() {
    let mut w = wake("control: engine.wake", 431, NOW);
    let pg = pg();
    let by = |w: &WakeView, inv: &Invocation| said_by(w, inv, &pg);
    assert_eq!(by(&w, &DZC), "dzc wake", "no client named: as before");
    for (client, dzc, doze) in [
        ("cli", "dzc wake", "doze containers wake"),
        ("top", "the live view", "the live view"),
        ("app", "the app", "the app"),
    ] {
        w.client = Some(client.into());
        assert_eq!(by(&w, &DZC), dzc, "{client}");
        assert_eq!(by(&w, &Invocation::DOZE), doze, "{client}");
    }
    w.client = Some("top".into());
    assert_eq!(
        line(&of_vm(&w), &[], &DZC, false).plain(),
        "woke in 431 ms for the live view"
    );
    // What `doze up` makes was made by the stack: nobody typed `run`.
    for (cause, client, want) in [
        ("control: container.create", "doze stack", "a stack"),
        ("control: container.start", "doze stack", "a stack"),
        ("control: container.create", "app", "the app"),
        ("control: container.create", "cli", "doze containers run"),
    ] {
        let mut made = wake(cause, 230, NOW);
        made.client = Some(client.into());
        assert_eq!(by(&made, &Invocation::DOZE), want, "{cause} {client}");
    }
    let mut start = wake("start", 80, NOW);
    assert_eq!(by(&start, &DZC), "docker start pg");
    start.client = Some("app".into());
    assert_eq!(by(&start, &DZC), "the app");
    assert_eq!(short(&start, &pg, &[], &DZC), "the app");
    let mut port = wake("published port 5432", 271, NOW);
    port.client = Some("app".into());
    assert_eq!(
        short(&port, &pg, &[], &DZC),
        "a connection",
        "a cause that is no client's keeps its words"
    );
}

fn said_by(w: &WakeView, inv: &Invocation, c: &Container) -> String {
    super::said(w, Some(c), &[], inv)
}

/// Audit 2026-12-09 (cli-06, tui-03): the VM's part of a container's wake comes first, with its own stages, and
/// the whole wait a moment later. Only the whole wait is said: `status -w` said 207 ms and then 214 ms for the
/// one wake, the live view 222 ms and then 237 ms.
#[test]
fn the_vms_part_of_a_containers_wake_is_never_said_on_its_own() {
    let mut c = pg();
    c.last_wake = Some(wake("published port 5432", 21, NOW));
    let all = [c];
    let part = wake("published port 5432 of 1a2b3c4d5e6f", 207, NOW + 5_000);
    assert!(pending(&part));
    assert_eq!(
        said(Some(&part), &all, true),
        "woke in 21 ms for a connection to :5432",
        "the wake before it stays until the whole one comes"
    );
    assert!(latest(Some(&part), &[]).is_none());
    for cause in [
        "exec tty of 1a2b3c4d5e6f",
        "start of 1a2b3c4d5e6f",
        "early, for exec of 1a2b3c4d5e6f",
    ] {
        assert!(pending(&wake(cause, 207, NOW)), "{cause}");
    }
    // The whole wait, which the engine keeps for itself too, is said; and a wake that wakes no container is.
    assert!(!pending(&cold("published port 5432 of 1a2b3c4d5e6f", NOW)));
    for cause in [
        "files of 1a2b3c4d5e6f",
        "control: engine.wake",
        "docker: POST /images/create",
        "start",
    ] {
        assert!(!pending(&wake(cause, 207, NOW)), "{cause}");
    }
}

/// Audit 2026-12-09 (cli-04, cli-10): a pull that woke the engine is said as one, never as Docker's API path; the
/// doctor's real tests wake it as the doctor, not as a `dzc wake` nobody typed.
#[test]
fn a_pull_and_the_doctor_are_said_in_words() {
    assert_eq!(
        cause("docker: POST /images/create", None, &[], &DZC),
        "docker pull"
    );
    let mut w = wake("control: engine.wake", 431, NOW);
    w.client = Some("doctor".into());
    assert_eq!(said_by(&w, &DZC, &pg()), "dzc doctor");
    assert_eq!(
        said_by(&w, &Invocation::DOZE, &pg()),
        "doze containers doctor"
    );
}

/// The containers' own verbs woke it: said as the command that was typed, through the door in use.
#[test]
fn a_wake_the_command_line_asked_for_is_its_own_command() {
    let pg = crate::container::tests::container("pg", ContainerPhase::Running);
    assert_eq!(
        cause("control: container.create", None, &[], &DZC),
        "dzc run"
    );
    let mut w = wake("start", 431, NOW);
    w.client = Some("cli".into());
    assert_eq!(
        said_by(&w, &Invocation::DOZE, &pg),
        "doze containers start pg"
    );
    w.cause = "attach".into();
    assert_eq!(said_by(&w, &DZC, &pg), "dzc run");
}
