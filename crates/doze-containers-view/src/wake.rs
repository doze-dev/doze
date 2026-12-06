//! The wake line: `woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`. A wake is known from the
//! engine's `wake` event while connected, and otherwise from what the engine keeps: the VM's `last_wake` on the
//! engine view and each container's own on its view.

use crate::format::{span, took};
use crate::invocation::Invocation;
use crate::text::Line;
use doze_containers_proto::control::{ContainerView, EventKind, Sleep, WakeView};

/// A wake is said under the list while it is this fresh, in milliseconds.
pub const FRESH_MS: u64 = 60_000;

/// The wake an event carries and the container it names, if it is one. `at_ms` is the event's time.
#[must_use]
pub fn of_event(kind: &EventKind, at_ms: u64) -> Option<(WakeView, Option<String>)> {
    match kind {
        EventKind::Wake {
            cause,
            took_ms,
            stages,
            container,
        } => Some((
            WakeView {
                cause: cause.clone(),
                took_ms: *took_ms,
                stages: stages.clone(),
                at_ms,
            },
            container.clone(),
        )),
        _ => None,
    }
}

/// A cause without the engine's framing: what was used, and the container it names (` of <id>`), if it names one.
fn parts(cause: &str) -> (&str, &str) {
    let cause = cause.strip_prefix("early, for ").unwrap_or(cause);
    let cause = cause
        .strip_prefix("a connection to ")
        .or_else(|| cause.strip_prefix("a datagram to "))
        .unwrap_or(cause);
    cause.split_once(" of ").unwrap_or((cause, ""))
}

fn named<'a>(containers: &'a [ContainerView], id: &str) -> Option<&'a ContainerView> {
    if id.is_empty() {
        return None;
    }
    containers
        .iter()
        .find(|c| c.id.starts_with(id) || c.name == id)
}

/// What asked for the wake, in a person's words, from the engine's `cause`: `a connection to :5432`,
/// `this shell`, `docker start pg`, `docker run`, `dzc wake`. `woken` is the container whose wake it is, when it
/// is a container's own (its cause does not name it). A cause this does not know is said as the engine wrote it.
#[must_use]
pub fn cause(
    cause: &str,
    woken: Option<&ContainerView>,
    containers: &[ContainerView],
    inv: &Invocation,
) -> String {
    let (what, id) = parts(cause);
    let who = || {
        woken.or_else(|| named(containers, id)).map_or_else(
            || id.chars().take(12).collect::<String>(),
            |c| c.name.clone(),
        )
    };
    let docker = |verb: &str| format!("docker {verb} {}", who()).trim_end().to_owned();
    if let Some(port) = what.strip_prefix("published port ") {
        return if port.ends_with("/udp") {
            format!("a datagram to :{port}")
        } else {
            format!("a connection to :{port}")
        };
    }
    match what {
        "exec" => return "this shell".to_owned(),
        "start" => return docker("start"),
        "attach" => return docker("attach"),
        "control: engine.wake" => return inv.cmd("wake"),
        _ => {}
    }
    let Some(call) = what.strip_prefix("docker: ") else {
        return what.to_owned();
    };
    if call == "POST /containers/create" {
        return "docker run".to_owned();
    }
    match call
        .strip_prefix("POST /containers/")
        .and_then(|r| r.strip_suffix("/start"))
    {
        Some(who) => {
            let name = named(containers, who).map_or_else(
                || who.chars().take(12).collect::<String>(),
                |c| c.name.clone(),
            );
            format!("docker start {name}")
        }
        None => format!("docker ({call})"),
    }
}

/// `woke in 431 ms for docker run`, with the stages after it when `stages` is asked for and there are some.
#[must_use]
pub fn line(
    w: &WakeView,
    woken: Option<&ContainerView>,
    containers: &[ContainerView],
    inv: &Invocation,
    stages: bool,
) -> Line {
    let mut l = Line::of(format!("woke in {} for ", took(w.took_ms)))
        .bright(cause(&w.cause, woken, containers, inv));
    if stages && !w.stages.is_empty() {
        let said: Vec<String> = w.stages.iter().map(|(n, ms)| format!("{n} {ms}")).collect();
        l = l.dim(format!(" · {}", said.join(" · ")));
    }
    l
}

/// For a wake by a connection: when the container it woke sleeps again (`sleeps again after 5m idle`), if its
/// own rule says.
#[must_use]
pub fn sleeps_again(
    w: &WakeView,
    woken: Option<&ContainerView>,
    containers: &[ContainerView],
) -> Option<String> {
    let (what, id) = parts(&w.cause);
    if !what.starts_with("published port ") {
        return None;
    }
    match woken.or_else(|| named(containers, id))?.sleep {
        Sleep::After(secs) => Some(format!(
            "sleeps again after {} idle",
            span(u64::from(secs) * 1000)
        )),
        Sleep::Default | Sleep::Never => None,
    }
}

/// The wake to say under the list: the freshest of the containers' own (each kept on its view) and the VM's,
/// with the container it is the wake of, when it is one's.
#[must_use]
pub fn latest<'a>(
    vm: Option<&'a WakeView>,
    containers: &'a [ContainerView],
) -> Option<(&'a WakeView, Option<&'a ContainerView>)> {
    let own = containers
        .iter()
        .filter_map(|c| c.last_wake.as_ref().map(|w| (w, Some(c))))
        .max_by_key(|(w, _)| w.at_ms);
    match (own, vm) {
        // A container woken with the VM asleep has both; its own says what a person did and the whole wait.
        (Some(o), Some(v)) if v.at_ms > o.0.at_ms => Some((v, None)),
        (Some(o), _) => Some(o),
        (None, v) => v.map(|v| (v, None)),
    }
}

/// Whether the wake is fresh enough to say under the list.
#[must_use]
pub fn fresh(w: &WakeView, now_ms: u64) -> bool {
    now_ms.saturating_sub(w.at_ms) <= FRESH_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;
    use doze_containers_proto::control::ContainerPhase;

    const DZC: Invocation = Invocation::DZC;

    fn wake(cause: &str, took_ms: u64) -> WakeView {
        WakeView {
            cause: cause.into(),
            took_ms,
            stages: vec![
                ("boot".into(), 210),
                ("agent".into(), 120),
                ("mounts".into(), 101),
            ],
            at_ms: 1_000_000,
        }
    }

    fn pg() -> ContainerView {
        let mut pg = container("pg", ContainerPhase::Running);
        pg.id = "1a2b3c4d5e6f00000000".into();
        pg.sleep = Sleep::After(300);
        pg
    }

    /// Board cli-04: `last     woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`.
    #[test]
    fn a_cold_wake_by_docker_run_says_how_long_and_where_the_time_went() {
        let w = wake("early, for docker: POST /containers/create", 431);
        assert_eq!(
            line(&w, None, &[], &DZC, true).plain(),
            "woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101"
        );
        assert_eq!(
            line(&w, None, &[], &DZC, false).plain(),
            "woke in 431 ms for docker run"
        );
    }

    /// The engine's five causes of a container's own wake (doze-containers #7), in a person's words: boards cli-06
    /// (`docker start pg`), cli-08 (a connection, and when it sleeps again) and tui (`this shell`).
    #[test]
    fn a_containers_own_wake_reads_as_what_a_person_did() {
        let pg = pg();
        let said = |c: &str| cause(c, Some(&pg), &[], &DZC);
        assert_eq!(said("published port 5432"), "a connection to :5432");
        assert_eq!(said("published port 5353/udp"), "a datagram to :5353/udp");
        assert_eq!(said("exec"), "this shell");
        assert_eq!(said("start"), "docker start pg");
        assert_eq!(said("attach"), "docker attach pg");
        let conn = wake("published port 5432", 702);
        assert_eq!(
            line(&conn, Some(&pg), &[], &DZC, false).plain(),
            "woke in 702 ms for a connection to :5432"
        );
        assert_eq!(
            sleeps_again(&conn, Some(&pg), &[]).as_deref(),
            Some("sleeps again after 5m idle")
        );
        assert_eq!(sleeps_again(&wake("start", 447), Some(&pg), &[]), None);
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
        assert_eq!(said("exec of 1a2b3c4d5e6f"), "this shell");
        assert_eq!(
            said("docker: POST /containers/1a2b3c4d5e6f/start"),
            "docker start pg"
        );
        assert_eq!(
            said("start of 0123456789abcdef"),
            "docker start 0123456789ab"
        );
        assert_eq!(
            sleeps_again(&wake("published port 5432 of 1a2b3c4d5e6f", 1), None, &all).as_deref(),
            Some("sleeps again after 5m idle")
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
    fn the_freshest_wake_is_the_one_said_and_it_goes_stale_after_a_minute() {
        let mut a = pg();
        a.last_wake = Some(wake("published port 5432", 702));
        let vm_before = WakeView {
            at_ms: 999_000,
            ..wake("published port 5432 of 1a2b3c4d5e6f", 400)
        };
        let all = [a];
        let (w, c) = latest(Some(&vm_before), &all).unwrap();
        assert_eq!((w.took_ms, c.map(|c| c.name.as_str())), (702, Some("pg")));
        let vm_after = WakeView {
            at_ms: 2_000_000,
            ..wake("control: engine.wake", 431)
        };
        let (w, c) = latest(Some(&vm_after), &all).unwrap();
        assert_eq!((w.took_ms, c.is_none()), (431, true));
        assert!(latest(None, &[]).is_none());
        assert!(fresh(w, 2_000_000 + 60_000) && !fresh(w, 2_000_000 + 60_001));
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
}
