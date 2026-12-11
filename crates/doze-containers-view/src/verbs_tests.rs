#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::container;
use doze_containers_proto::control::ContainerPhase;
use doze_runspec::{HostPort, PortMapping, Protocol};

fn text(l: &Line) -> String {
    l.0.iter().map(|s| s.text.as_str()).collect()
}

#[test]
fn each_verb_says_what_it_did_to_the_container_by_name() {
    assert_eq!(text(&did_line("web", Did::Started, None)), "● web started");
    assert_eq!(
        text(&did_line("pg", Did::Woke, Some(700))),
        "● pg woke in 0.7 s"
    );
    assert_eq!(text(&did_line("web", Did::Stopped, None)), "· web stopped");
    assert_eq!(
        text(&did_line("web", Did::WasStopped, None)),
        "· web was already stopped"
    );
}

#[test]
fn a_stack_container_is_said_honestly_and_one_run_by_hand_or_compose_is_not() {
    let mut c = container("shop-api", ContainerPhase::Running);
    assert!(stack_stop(&c).is_none() && stack_rm(&c).is_none());
    c.stack = Some("shop".into());
    c.request.labels.insert(BLOCK_LABEL.into(), "api".into());
    let said: Vec<String> = stack_stop(&c).unwrap().iter().map(text).collect();
    assert_eq!(
        said,
        [
            "shop-api belongs to the stack shop: doze marks it failed until it is woken again",
            "to put it to sleep the stack's way: doze sleep api   (in shop)",
        ]
    );
    c.request.ports.push(PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(8080),
        container_port: 80,
        protocol: Protocol::Tcp,
    });
    assert!(
        text(&stack_stop(&c).unwrap()[0]).ends_with("starts it again at the next connection to it")
    );
    assert!(text(&stack_rm(&c).unwrap()[0]).contains("cannot wake until the stack makes it again"));
    c.request
        .labels
        .insert(COMPOSE_PROJECT.into(), "shop".into());
    assert!(
        stack_stop(&c).is_none(),
        "a Compose project restarts nothing"
    );
}

#[test]
fn the_engines_old_verbs_name_their_new_place() {
    let p = engine_verb("stop", " --force", &Invocation::DOZE);
    assert_eq!(p.code.exit, 2);
    assert_eq!(
        p.message,
        "`stop` stops containers: name one, or use `engine stop` for the engine itself"
    );
    assert_eq!(
        p.fix.as_deref(),
        Some("doze containers engine stop --force")
    );
    assert_eq!(
        engine_verb("logs", "", &Invocation::DZC).fix.as_deref(),
        Some("dzc engine logs")
    );
    assert_eq!(
        engine_flag("stop", "--force", &Invocation::DZC)
            .fix
            .as_deref(),
        Some("dzc engine stop --force")
    );
}

#[test]
fn the_docker_line_names_the_shell_init_of_the_door_used() {
    assert_eq!(
        text(&docker_too(&Invocation::DZC)),
        "Docker's CLI works too: eval \"$(dzc shell-init)\""
    );
}

/// `sleep NAME`'s refusals are the app's rule in its words, each with what to do instead; asleep already is not one.
#[test]
fn a_container_that_cannot_sleep_is_refused_with_the_apps_words_and_a_fix() {
    let port = PortMapping {
        host_ip: None,
        host_port: HostPort::Fixed(8080),
        container_port: 80,
        protocol: Protocol::Tcp,
    };
    let with = |name: &str, phase| {
        let mut c = container(name, phase);
        c.request.ports.push(port.clone());
        c
    };
    let mut stack = with("shop-api", ContainerPhase::Running);
    stack.stack = Some("shop".into());
    stack
        .request
        .labels
        .insert(BLOCK_LABEL.into(), "api".into());
    let table: [(ContainerView, Option<(&str, &str)>); 7] = [
        (with("web", ContainerPhase::Running), None),
        (with("web", ContainerPhase::Dozing), None),
        (with("pg", ContainerPhase::Asleep), None),
        (
            with("job", ContainerPhase::Exited),
            Some((
                "job is stopped, and a stopped container does not sleep",
                "doze containers start job",
            )),
        ),
        (
            with("web", ContainerPhase::Waking),
            Some(("web is waking", "doze containers sleep web")),
        ),
        (
            container("bare", ContainerPhase::Running),
            Some((
                "bare has no address, so nothing would wake it again: Stop it instead",
                "doze containers stop bare",
            )),
        ),
        (
            stack,
            Some((
                "shop-api belongs to a stack: it sleeps with its stack",
                "doze sleep api   (in shop)",
            )),
        ),
    ];
    for (c, want) in table {
        let got = sleep_refusal(&c, true, &Invocation::DOZE);
        let got = got
            .as_ref()
            .map(|p| (p.message.as_str(), p.fix.as_deref().unwrap_or("")));
        assert_eq!(got, want, "{} {:?}", c.name, c.phase);
    }
    let p = sleep_force_named(&Invocation::dzc());
    assert_eq!(p.fix.as_deref(), Some("dzc sleep --force"));
}
