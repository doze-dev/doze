//! The wake line: `woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`. A wake is known from the
//! engine's `wake` event while connected, and from the engine's kept `last_wake` otherwise.

use crate::format::{span, took};
use crate::invocation::Invocation;
use crate::text::Line;
use doze_containers_proto::control::{ContainerView, EventKind, Sleep, WakeView};

/// A wake is said under the list while it is this fresh, in milliseconds.
pub const FRESH_MS: u64 = 60_000;

/// The wake an event carries, if it is one. `at_ms` is the event's time.
#[must_use]
pub fn of_event(kind: &EventKind, at_ms: u64) -> Option<WakeView> {
    match kind {
        EventKind::Wake {
            cause,
            took_ms,
            stages,
        } => Some(WakeView {
            at_ms,
            cause: cause.clone(),
            took_ms: *took_ms,
            stages: stages.clone(),
        }),
        _ => None,
    }
}

/// The published port a cause names (`a connection to published port 5432 of 1a2b…`), and the container's id as
/// the engine wrote it.
fn port_of(cause: &str) -> Option<(&str, &str)> {
    let rest = cause
        .strip_prefix("a connection to published port ")
        .or_else(|| cause.strip_prefix("a datagram to published port "))?;
    let (port, id) = rest.split_once(" of ").unwrap_or((rest, ""));
    Some((port, id))
}

fn named<'a>(containers: &'a [ContainerView], id: &str) -> Option<&'a ContainerView> {
    if id.is_empty() {
        return None;
    }
    containers
        .iter()
        .find(|c| c.id.starts_with(id) || c.name == id)
}

/// What asked for the wake, in a person's words, from the engine's `cause`: `docker run`, `docker start pg`,
/// `a connection to :5432`, `dzc wake`. A cause this does not know is said as the engine wrote it.
#[must_use]
pub fn cause(cause: &str, containers: &[ContainerView], inv: &Invocation) -> String {
    let cause = cause.strip_prefix("early, for ").unwrap_or(cause);
    if let Some((port, _)) = port_of(cause) {
        return if cause.starts_with("a datagram") {
            format!("a datagram to :{port}")
        } else {
            format!("a connection to :{port}")
        };
    }
    if cause == "control: engine.wake" {
        return inv.cmd("wake");
    }
    let Some(call) = cause.strip_prefix("docker: ") else {
        return cause.to_owned();
    };
    if call == "POST /containers/create" {
        return "docker run".to_owned();
    }
    if let Some(who) = call
        .strip_prefix("POST /containers/")
        .and_then(|r| r.strip_suffix("/start"))
    {
        let name = named(containers, who).map_or_else(
            || who.chars().take(12).collect::<String>(),
            |c| c.name.clone(),
        );
        return format!("docker start {name}");
    }
    format!("docker ({call})")
}

/// `woke in 431 ms for docker run`, with the stages after it when `stages` is asked for and there are some.
#[must_use]
pub fn line(w: &WakeView, containers: &[ContainerView], inv: &Invocation, stages: bool) -> Line {
    let mut l = Line::of(format!("woke in {} for ", took(w.took_ms)))
        .bright(cause(&w.cause, containers, inv));
    if stages && !w.stages.is_empty() {
        let said: Vec<String> = w.stages.iter().map(|(n, ms)| format!("{n} {ms}")).collect();
        l = l.dim(format!(" · {}", said.join(" · ")));
    }
    l
}

/// For a wake by a connection: when the container it woke sleeps again (`sleeps again after 5m idle`), if its
/// own rule says.
#[must_use]
pub fn sleeps_again(w: &WakeView, containers: &[ContainerView]) -> Option<String> {
    let cause = w.cause.strip_prefix("early, for ").unwrap_or(&w.cause);
    let (_, id) = port_of(cause)?;
    match named(containers, id)?.sleep {
        Sleep::After(secs) => Some(format!(
            "sleeps again after {} idle",
            span(u64::from(secs) * 1000)
        )),
        Sleep::Default | Sleep::Never => None,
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

    fn wake(cause: &str, took_ms: u64) -> WakeView {
        WakeView {
            at_ms: 1_000_000,
            cause: cause.into(),
            took_ms,
            stages: vec![
                ("boot".into(), 210),
                ("agent".into(), 120),
                ("mounts".into(), 101),
            ],
        }
    }

    /// Board cli-04: `last     woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`.
    #[test]
    fn a_cold_wake_by_docker_run_says_how_long_and_where_the_time_went() {
        let w = wake("early, for docker: POST /containers/create", 431);
        assert_eq!(
            line(&w, &[], &Invocation::dzc(), true).plain(),
            "woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101"
        );
        assert_eq!(
            line(&w, &[], &Invocation::dzc(), false).plain(),
            "woke in 431 ms for docker run"
        );
    }

    /// Board cli-06: `woke in 447 ms for docker start pg`; board cli-08: a connection, and when it sleeps again.
    #[test]
    fn a_wake_names_the_container_and_a_connection_its_port() {
        let mut pg = container("pg", ContainerPhase::Running);
        pg.id = "1a2b3c4d5e6f00000000".into();
        pg.sleep = Sleep::After(300);
        let all = [pg];
        let start = wake("docker: POST /containers/1a2b3c4d5e6f/start", 447);
        assert_eq!(
            line(&start, &all, &Invocation::dzc(), false).plain(),
            "woke in 447 ms for docker start pg"
        );
        let conn = wake("a connection to published port 5432 of 1a2b3c4d5e6f", 702);
        assert_eq!(
            line(&conn, &all, &Invocation::dzc(), false).plain(),
            "woke in 702 ms for a connection to :5432"
        );
        assert_eq!(
            sleeps_again(&conn, &all).as_deref(),
            Some("sleeps again after 5m idle")
        );
        assert_eq!(sleeps_again(&start, &all), None);
    }

    #[test]
    fn the_engines_other_causes_read_as_what_a_person_did() {
        let d = Invocation::doze();
        assert_eq!(
            cause("control: engine.wake", &[], &d),
            "doze containers wake"
        );
        assert_eq!(
            cause("control: engine.wake", &[], &Invocation::dzc()),
            "dzc wake"
        );
        assert_eq!(
            cause("a datagram to published port 53/udp of abc", &[], &d),
            "a datagram to :53/udp"
        );
        assert_eq!(
            cause(
                "docker: POST /containers/0123456789abcdef0123/start",
                &[],
                &d
            ),
            "docker start 0123456789ab"
        );
        assert_eq!(
            cause("docker: GET /images/json", &[], &d),
            "docker (GET /images/json)"
        );
        assert_eq!(cause("files of abc", &[], &d), "files of abc");
    }

    #[test]
    fn an_event_becomes_the_same_wake_the_engine_keeps_and_goes_stale_after_a_minute() {
        let kind = EventKind::Wake {
            cause: "control: engine.wake".into(),
            took_ms: 9,
            stages: Vec::new(),
        };
        let w = of_event(&kind, 77).unwrap_or_else(|| wake("", 0));
        assert_eq!(
            (w.at_ms, w.took_ms, w.cause.as_str()),
            (77, 9, "control: engine.wake")
        );
        assert!(of_event(&EventKind::ContainerRemoved { id: "x".into() }, 1).is_none());
        assert!(fresh(&w, 77 + 60_000) && !fresh(&w, 77 + 60_001));
    }
}
