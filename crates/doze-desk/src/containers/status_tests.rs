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

/// One count (owner, 2026-12-14): the status line, the list's summary and the list head's cells say the same numbers
/// in the same words, for containers awake, waking, asleep, dozing, stopped and failed, a stop someone asked for
/// that needed SIGKILL after the grace among the stopped.
#[test]
fn the_status_line_the_list_summary_and_the_cells_count_alike() {
    use doze_containers_client::control::ContainerPhase as P;
    let mut e = day();
    let template = e.containers.first().cloned().unwrap();
    let made = |name: &str, phase: P, code: Option<i32>, by: Option<&str>, forced: Option<u32>| {
        let mut c = template.clone();
        c.name = name.to_owned();
        c.id = format!("{name:0<64}");
        c.phase = phase;
        c.exit_code = code;
        c.stopped_by = by.map(str::to_owned);
        c.killed_after_secs = forced;
        c.memory_bytes = None;
        c
    };
    e.containers = vec![
        made("web", P::Running, None, None, None),
        made("waking", P::Waking, None, None, None),
        made("mail", P::Asleep, None, None, None),
        made("frozen", P::Dozing, None, None, None),
        made("job", P::Exited, Some(0), None, None),
        made("never", P::Created, None, None, None),
        made("cron", P::Exited, Some(137), Some("cli"), Some(10)),
        made("broken", P::Exited, Some(1), None, None),
        made("killed", P::Exited, Some(137), None, None),
    ];
    let now = e.engine.as_ref().unwrap().since_ms.unwrap_or(0);
    let bar = line(own_now(), &e, None, now).running;
    let summary = crate::containers::containers(&e, true, now).summary;
    let cells: Vec<String> = crate::containers::order::chips(&e, None)
        .into_iter()
        .skip(1)
        .map(|c| c.label)
        .collect();
    assert_eq!(bar, "2 awake · 2 asleep · 3 stopped · 2 failed");
    assert_eq!(
        summary, bar,
        "the list's summary is the status line's count"
    );
    assert_eq!(cells, ["Awake 2", "Asleep 2", "Stopped 3", "Failed 2"]);
    let from_cells: Vec<String> = cells
        .iter()
        .map(|c| {
            let (word, n) = c.split_once(' ').unwrap();
            format!("{n} {}", word.to_lowercase())
        })
        .collect();
    assert_eq!(
        bar,
        from_cells.join(" · "),
        "each cell's figure, in the line's words"
    );
    let under = doze_containers_view::container::Under {
        engine: e.engine.as_ref(),
        docker: None,
        hidden: 0,
        failed: 0,
        now_ms: now,
        os: doze_containers_view::Os::Mac,
        inv: &doze_containers_view::Invocation::DZC,
    };
    let footer = doze_containers_view::container::under(&e.containers, &under);
    assert_eq!(
        footer.first().map(|l| l.plain()),
        Some("9 containers · 2 awake · 1 dozing · 1 asleep · 3 stopped · 2 failed".into()),
        "dzc's footer counts alike, with the dozing one by itself"
    );
}
