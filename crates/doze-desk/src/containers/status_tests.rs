#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{day, docker_facts};
use doze_containers_view::docker::{ContextState, DefaultSocket};

fn own_now() -> Own {
    Own {
        bytes: Some(142 << 20),
        cpu: Some(0.31),
    }
}

#[test]
fn the_app_says_its_own_memory_and_cpu_and_nothing_it_does_not_know() {
    let e = EngineState::default();
    assert_eq!(line(own_now(), &e, None, 0).own, "Doze 142 MB · 0.3% CPU");
    let busy = Own {
        bytes: Some(142 << 20),
        cpu: Some(14.4),
    };
    assert_eq!(line(busy, &e, None, 0).own, "Doze 142 MB · 14% CPU");
    assert_eq!(line(Own::default(), &e, None, 0).own, "Doze");
    let first = Own {
        bytes: Some(90 << 20),
        cpu: None,
    };
    assert_eq!(line(first, &e, None, 0).own, "Doze 90 MB");
}

#[test]
fn the_engine_and_the_count_come_from_what_the_engine_said() {
    let e = day();
    let now = e.engine.as_ref().unwrap().since_ms.unwrap_or(0) + 41 * 60_000;
    let l = line(own_now(), &e, Some(&docker_facts()), now);
    let (dot, words) = l.engine.unwrap();
    assert_eq!(dot, "g");
    assert!(words.starts_with("engine awake"), "{words}");
    assert_eq!(
        l.running, "4 awake · 1 asleep",
        "the Containers tab's own counts: an asleep container is not called running"
    );
    let mut none = EngineState::default();
    assert_eq!(
        line(own_now(), &none, None, 0).engine,
        None,
        "not looked for yet"
    );
    none.reach = Reach::NoEngine;
    let l = line(own_now(), &none, Some(&docker_facts()), 0);
    assert_eq!(
        l.engine,
        Some(("z", "no containers engine running".to_owned()))
    );
    assert_eq!(l.running, "");
    assert_eq!(l.docker, None, "nothing to point at");
}

#[test]
fn docker_is_amber_only_when_it_points_at_another_engine() {
    let mut d = docker_facts();
    let said = docker(&d);
    assert!(
        said.calm,
        "Doze runs containers itself: not pointed is no warning"
    );
    assert!(!docker_matters(&d), "and the line leaves it out");
    assert_eq!(said.text, "docker is not pointed here; none is needed");
    assert_eq!(said.fix, Some(Fix::PointHere));
    assert_eq!(said.fix.unwrap().label(), "Show how");
    d.default_socket = DefaultSocket {
        path: "/var/run/docker.sock".into(),
        holder: Holder::Colima,
        target: Some("/Users/you/.colima/default/docker.sock".into()),
        live: true,
    };
    assert_eq!(docker(&d).text, "docker points at Colima");
    d.context = ContextState::Present;
    d.current_context = Some("doze".into());
    assert_eq!(
        docker(&d),
        DockerSaid {
            calm: true,
            text: "docker → Doze".into(),
            fix: None
        }
    );
    d.cli = None;
    assert_eq!(
        docker(&d).text,
        "none needed: doze containers run works without docker"
    );
    assert!(!docker_matters(&d));
}
