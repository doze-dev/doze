#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::container;
use doze_containers_proto::control::ContainerPhase;

fn running(command: &[&str]) -> ContainerView {
    let mut c = container("web", ContainerPhase::Running);
    if !command.is_empty() {
        c.request.command = Some(command.iter().map(|w| (*w).to_owned()).collect());
    }
    c
}

#[test]
fn a_vite_dev_server_on_its_default_port_is_told_its_switch() {
    assert_eq!(
        said(&running(&["npm", "run", "dev"]), 5173),
        "inside the container only (127.0.0.1): nothing outside it reaches this. \
         Start the server on 0.0.0.0 (for Vite, --host)."
    );
}

#[test]
fn the_command_names_the_server_before_the_port_does() {
    // Flask on Vite's port is still Flask: its command says so.
    let c = running(&["flask", "run", "--port", "5173"]);
    assert_eq!(
        server_of(&c, 5173),
        Some(("Flask", "--host 0.0.0.0".into()))
    );
    // A path is read by its last part, and a shell's one string by its words.
    let c = running(&["sh", "-c", "/app/node_modules/.bin/vite --port 3000"]);
    assert_eq!(server_of(&c, 3000), Some(("Vite", "--host".into())));
}

#[test]
fn a_switch_that_names_the_port_names_the_one_it_listens_on() {
    let c = running(&["python", "manage.py", "runserver"]);
    assert_eq!(
        server_of(&c, 8000),
        Some(("Django", "runserver 0.0.0.0:8000".into()))
    );
    let c = running(&["gunicorn", "app:app"]);
    assert_eq!(
        server_of(&c, 8001),
        Some(("Gunicorn", "--bind 0.0.0.0:8001".into()))
    );
}

#[test]
fn a_port_everyone_uses_names_no_server_and_nothing_is_guessed() {
    for port in [3000, 5000, 8000, 8080] {
        let c = running(&[]);
        assert_eq!(server_of(&c, port), None, "{port}");
        assert!(
            said(&c, port).ends_with("Start the server on 0.0.0.0."),
            "{port}"
        );
    }
}

#[test]
fn every_rule_is_reached_by_a_word_or_a_port_and_each_once() {
    for s in SERVERS {
        assert!(!s.words.is_empty() || s.port.is_some(), "{}", s.name);
        let name = SERVERS.iter().filter(|o| o.name == s.name).count();
        assert_eq!(name, 1, "{}", s.name);
    }
    let ports: Vec<u16> = SERVERS.iter().filter_map(|s| s.port).collect();
    for p in &ports {
        assert_eq!(ports.iter().filter(|o| *o == p).count(), 1, "{p}");
    }
}

#[test]
fn alone_is_only_a_server_on_loopback_with_nothing_on_its_interfaces() {
    let mut c = running(&[]);
    for (listening, loopback, alone_now) in [
        (None, None, false),
        (Some(vec![]), None, false),
        (Some(vec![]), Some(vec![]), false),
        (Some(vec![]), Some(vec![5173]), true),
        (Some(vec![8080]), Some(vec![5173]), false),
    ] {
        c.listening = listening.clone();
        c.loopback_only = loopback.clone();
        assert_eq!(alone(&c), alone_now, "{listening:?} {loopback:?}");
    }
}
