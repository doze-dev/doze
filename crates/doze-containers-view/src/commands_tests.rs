#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::container::COMPOSE_PROJECT;
use crate::container::tests::container;
use doze_runspec::{HostPort, PortMapping, Protocol};
use serde_json::json;

fn engine(vm: &str, running: u32) -> EngineView {
    serde_json::from_value(json!({
        "vm": vm, "running": running, "version": "0.1.2",
        "connect_wakes_in_ms": 702, "wakes_in_ms": 431
    }))
    .unwrap()
}

/// Storyboard app-13.
#[test]
fn a_sleeping_container_answers_the_verbs_a_module_does_with_its_own_commands() {
    let mut db = container("blog-db-1", ContainerPhase::Asleep);
    db.image = "postgres:17".into();
    db.request
        .labels
        .insert(COMPOSE_PROJECT.into(), "blog".into());
    db.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(5432),
        container_port: 5432,
        protocol: Protocol::Tcp,
    });
    let e = engine("asleep", 0);
    let got: Vec<(String, String, String)> =
        of_container(&db, Some(&e), &Invocation::DOZE, (true, false))
            .into_iter()
            .map(|c| (c.label, c.note, c.cli))
            .collect();
    let want = [
        (
            "Wake blog-db-1",
            "usually 0.7 s",
            "doze containers start blog-db-1",
        ),
        (
            "Logs of blog-db-1",
            "container · blog · asleep",
            "doze containers logs blog-db-1",
        ),
        (
            "Shell in blog-db-1",
            "wakes it",
            "doze containers exec -it blog-db-1 sh",
        ),
        ("Copy the address of blog-db-1", "localhost:5432", ""),
        ("Open blog-db-1", "container · blog · asleep", ""),
    ];
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(want) {
        assert_eq!((g.0.as_str(), g.1.as_str(), g.2.as_str()), w);
    }
}

#[test]
fn an_awake_one_can_be_stopped_and_a_stopped_one_started() {
    let up = container("happy_kare", ContainerPhase::Running);
    let got = of_container(&up, None, &Invocation::DZC, (true, false));
    assert_eq!(got[0].what, What::Stop);
    assert_eq!(got[1].note, "container · awake");
    assert_eq!(
        got[2].note, "",
        "a shell in an awake container wakes nothing"
    );
    assert!(
        got.iter().all(|c| c.what != What::Sleep),
        "nothing would wake it: no Sleep"
    );
    let down = container("job", ContainerPhase::Exited);
    let got = of_container(&down, None, &Invocation::DZC, (true, false));
    assert_eq!(
        (got[0].what.clone(), got[0].label.as_str()),
        (What::Start, "Start job")
    );
    assert!(got.iter().all(|c| c.what != What::Shell));
}

#[test]
fn an_awake_one_a_connection_wakes_can_be_put_to_sleep_a_stacks_the_stacks_way() {
    let mut up = container("web", ContainerPhase::Running);
    up.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(8080),
        container_port: 80,
        protocol: Protocol::Tcp,
    });
    let got = of_container(&up, None, &Invocation::DOZE, (true, false));
    assert_eq!(
        (got[0].what.clone(), got[1].what.clone()),
        (What::Stop, What::Sleep)
    );
    assert_eq!(
        (got[1].label.as_str(), got[1].cli.as_str()),
        ("Sleep web", "doze containers sleep web"),
        "the terminal's own line beside it"
    );
    up.stack = Some("shop".into());
    up.request
        .labels
        .insert(crate::verbs::BLOCK_LABEL.into(), "web".into());
    let got = of_container(&up, None, &Invocation::DOZE, (true, false));
    assert_eq!(
        (got[1].what.clone(), got[1].cli.as_str()),
        (What::Sleep, "doze sleep web   (in shop)"),
        "a stack's: asked of its stack, so the stack's command"
    );
    up.phase = ContainerPhase::Asleep;
    let got = of_container(&up, None, &Invocation::DOZE, (true, false));
    assert_eq!(
        (got[0].what.clone(), got[0].cli.as_str()),
        (What::Wake, "doze wake web   (in shop)")
    );
}

/// ⌘K on a doze stack's container: Turn off where Stop would be, Turn on where Start would be and once its stack
/// turned it off, each typed as the stack's own command; one of the person's own keeps Stop and Start.
#[test]
fn a_stacks_container_is_turned_off_and_on_the_stacks_way() {
    let stacks = |phase| {
        let mut c = container("post-mail", phase);
        c.stack = Some("post".into());
        c.request
            .labels
            .insert(crate::verbs::BLOCK_LABEL.into(), "mail".into());
        c
    };
    let first = |c: &ContainerView, off: bool| {
        let got = of_container(c, None, &Invocation::DOZE, (true, off));
        let c = got[0].clone();
        (c.what, c.label, c.cli)
    };
    let s = |w: What, l: &str, c: &str| (w, l.to_owned(), c.to_owned());
    use ContainerPhase::{Asleep, Exited, Running};
    let table = [
        (
            stacks(Running),
            false,
            s(
                What::Stop,
                "Turn off post-mail",
                "doze off mail   (in post)",
            ),
        ),
        (
            stacks(Asleep),
            false,
            s(What::Wake, "Wake post-mail", "doze wake mail   (in post)"),
        ),
        (
            stacks(Asleep),
            true,
            s(What::Start, "Turn on post-mail", "doze on mail   (in post)"),
        ),
        (
            stacks(Exited),
            false,
            s(What::Start, "Turn on post-mail", "doze on mail   (in post)"),
        ),
        (
            container("web", Running),
            false,
            s(What::Stop, "Stop web", "doze containers stop web"),
        ),
        (
            container("job", Exited),
            true,
            s(What::Start, "Start job", "doze containers start job"),
        ),
    ];
    for (c, off, want) in table {
        assert_eq!(first(&c, off), want, "{} off={off}", c.name);
    }
}

#[test]
fn the_engine_sleeps_or_wakes_and_says_what_a_sleep_stops() {
    let sleep = of_engine(&engine("awake", 4), &Invocation::DOZE).unwrap();
    assert_eq!(
        (
            sleep.label.as_str(),
            sleep.note.as_str(),
            sleep.cli.as_str(),
            sleep.asks
        ),
        (
            "Sleep the containers engine",
            "stops 4 containers",
            "doze containers sleep",
            true
        )
    );
    let empty = of_engine(&engine("awake", 0), &Invocation::DZC).unwrap();
    assert_eq!(
        (empty.note.as_str(), empty.cli.as_str(), empty.asks),
        ("", "dzc sleep", false)
    );
    let wake = of_engine(&engine("asleep", 0), &Invocation::DOZE).unwrap();
    assert_eq!(
        (wake.what, wake.note.as_str()),
        (What::WakeEngine, "usually 0.4 s")
    );
    assert_eq!(of_engine(&engine("waking", 0), &Invocation::DOZE), None);
}
