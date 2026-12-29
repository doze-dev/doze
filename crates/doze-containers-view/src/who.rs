//! Who did a thing, and why, in a person's words, from what the engine says: the control client that asked
//! (`app`, `top`, `cli` in its hello), who stopped a container (`stopped_by`), what a container's wake is for while
//! it lasts (`waking_for`) and why the VM slept early (`slept_because`). A word the engine sends that this does not
//! know is said as the engine wrote it, never dropped and never guessed into another.

use crate::Container;
use crate::invocation::{Invocation, Os};
use doze_containers_proto::control::{ContainerPhase, EngineView, VmPhase};

/// A control client by the name in its hello: `the app`, `the live view`, the command as it was typed (`dzc`,
/// `doze containers`) for the command line, and `dzc doctor` for the doctor's real tests (their wake is not a
/// `dzc wake` anybody typed).
#[must_use]
pub fn client(name: &str, inv: &Invocation) -> String {
    match name {
        "app" => "the app".to_owned(),
        "top" => "the live view".to_owned(),
        "cli" => inv.program().to_owned(),
        "doctor" => inv.cmd("doctor"),
        // The daemon of a stack (`doze up`), which names itself so to the engine.
        "doze stack" => "a stack".to_owned(),
        other => other.to_owned(),
    }
}

/// Who stopped `c`, while it is stopped: `by docker stop`, `by docker kill`, `by docker compose`, `by the app`,
/// `by the live view`, `by dzc`. Nothing when it exited by itself, or the engine does not say.
#[must_use]
pub fn stopped_by(c: &Container, inv: &Invocation) -> Option<String> {
    if !matches!(c.phase, ContainerPhase::Exited) {
        return None;
    }
    let by = c.stopped_by.as_deref().filter(|b| !b.is_empty())?;
    Some(match by {
        // Compose names itself in its calls; which of its commands (stop, down, restart) it was is not said.
        "compose stop" | "compose kill" => "by docker compose".to_owned(),
        "docker stop" | "docker kill" => format!("by {by}"),
        other => format!("by {}", client(other, inv)),
    })
}

/// What a waking container's wake is for, while it lasts: `a connection is waiting`, `a shell is waiting`. Nothing
/// in any other phase, or when the engine does not say.
#[must_use]
pub fn waking_for(c: &Container) -> Option<String> {
    if c.phase != ContainerPhase::Waking {
        return None;
    }
    let what = c.waking_for.as_deref().filter(|w| !w.is_empty())?;
    if let Some(port) = what.strip_prefix("published port ") {
        return Some(
            if port.ends_with("/udp") {
                "a datagram is waiting"
            } else {
                "a connection is waiting"
            }
            .to_owned(),
        );
    }
    Some(match what {
        "exec tty" => "a shell is waiting".to_owned(),
        "exec" => "a command is waiting (docker exec)".to_owned(),
        "start" => "asked to start".to_owned(),
        "attach" => "docker attach is waiting".to_owned(),
        other => format!("for {other}"),
    })
}

/// Why the engine sleeps before its warm window ran out, while it sleeps: `the Mac was short of memory`, `it held
/// 900 MB while idle`, `put to sleep by the app`. Nothing when it slept on schedule, or the engine does not say.
#[must_use]
pub fn slept_because(v: &EngineView, inv: &Invocation, os: Os) -> Option<String> {
    if v.vm != VmPhase::Asleep {
        return None;
    }
    let why = v.slept_because.as_deref().filter(|w| !w.is_empty())?;
    Some(match why {
        "memory was short" => match os {
            Os::Mac => "the Mac was short of memory".to_owned(),
            _ => "the machine was short of memory".to_owned(),
        },
        "asked by the engine" => "put to sleep by the engine".to_owned(),
        other => match other.strip_prefix("asked by ") {
            Some(who) => format!("put to sleep by {}", client(who, inv)),
            None => other.to_owned(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;

    #[test]
    fn a_client_is_named_as_a_person_knows_it() {
        assert_eq!(client("app", &Invocation::DZC), "the app");
        assert_eq!(client("top", &Invocation::DZC), "the live view");
        assert_eq!(client("cli", &Invocation::DZC), "dzc");
        assert_eq!(client("cli", &Invocation::DOZE), "doze containers");
        assert_eq!(client("aws", &Invocation::DZC), "aws");
    }

    #[test]
    fn who_stopped_it_is_said_only_while_it_is_stopped() {
        let mut c = container("happy_kare", ContainerPhase::Exited);
        let by = |c: &Container| stopped_by(c, &Invocation::DZC);
        assert_eq!(by(&c), None, "it exited by itself");
        for (sent, said) in [
            ("docker stop", "by docker stop"),
            ("docker kill", "by docker kill"),
            ("compose stop", "by docker compose"),
            ("app", "by the app"),
            ("top", "by the live view"),
            ("cli", "by dzc"),
            ("something new", "by something new"),
        ] {
            c.stopped_by = Some(sent.to_owned());
            assert_eq!(by(&c).as_deref(), Some(said), "{sent}");
        }
        c.phase = ContainerPhase::Running;
        assert_eq!(by(&c), None);
    }

    #[test]
    fn a_wake_says_what_it_is_for_while_it_lasts() {
        let mut c = container("blog-db-1", ContainerPhase::Waking);
        assert_eq!(waking_for(&c), None, "the engine did not say");
        for (sent, said) in [
            ("published port 5432", "a connection is waiting"),
            ("published port 5353/udp", "a datagram is waiting"),
            ("exec tty", "a shell is waiting"),
            ("exec", "a command is waiting (docker exec)"),
            ("start", "asked to start"),
            ("attach", "docker attach is waiting"),
            ("dns", "for dns"),
        ] {
            c.waking_for = Some(sent.to_owned());
            assert_eq!(waking_for(&c).as_deref(), Some(said), "{sent}");
        }
        c.phase = ContainerPhase::Running;
        assert_eq!(waking_for(&c), None);
    }

    #[test]
    fn an_early_sleep_says_why_and_one_on_schedule_says_nothing() {
        let mut v: EngineView = serde_json::from_str(
            r#"{"version":"0.1.0","vm":"asleep","running":0,"footprint_bytes":0,"wakes":0,"wakes_in_ms":null}"#,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
        let why = |v: &EngineView, os| slept_because(v, &Invocation::DZC, os);
        assert_eq!(why(&v, Os::Mac), None);
        for (sent, mac, linux) in [
            (
                "memory was short",
                "the Mac was short of memory",
                "the machine was short of memory",
            ),
            (
                "it held 900 MB while idle",
                "it held 900 MB while idle",
                "it held 900 MB while idle",
            ),
            (
                "asked by app",
                "put to sleep by the app",
                "put to sleep by the app",
            ),
            ("asked by cli", "put to sleep by dzc", "put to sleep by dzc"),
            (
                "asked by the engine",
                "put to sleep by the engine",
                "put to sleep by the engine",
            ),
        ] {
            v.slept_because = Some(sent.to_owned());
            assert_eq!(why(&v, Os::Mac).as_deref(), Some(mac), "{sent}");
            assert_eq!(why(&v, Os::Linux).as_deref(), Some(linux), "{sent}");
        }
        v.vm = VmPhase::Awake;
        assert_eq!(why(&v, Os::Mac), None, "said only while it sleeps");
    }
}
