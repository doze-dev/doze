#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day};
use doze_containers_client::control::ContainerPhase;

/// The day's blog: web waits for api, api for db; db asleep, api stopped, web awake.
fn blog() -> EngineState {
    let mut e = day();
    for c in &mut e.containers {
        let waits = match c.name.as_str() {
            "blog-web-1" => "api:service_started:false",
            "blog-api-1" => "db:service_healthy:true",
            _ => continue,
        };
        c.request
            .labels
            .insert(compose::DEPENDS_ON.into(), waits.into());
        if c.name == "blog-api-1" {
            c.phase = ContainerPhase::Exited;
        }
    }
    e
}

/// The head says how many are awake of all of them, and what each button would ask, in order.
#[test]
fn a_projects_head_and_what_its_buttons_ask() {
    let e = blog();
    let p = of(&e, "blog").unwrap();
    assert_eq!(p.awake, "1 of 3 awake");
    assert_eq!(p.members, ["blog-db-1", "blog-api-1", "blog-web-1"]);
    assert_eq!(
        p.start,
        ["blog-api-1"],
        "the stopped one alone; asleep is not stopped"
    );
    assert_eq!(p.stop, ["blog-web-1", "blog-db-1"], "dependants first");
    assert_eq!(p.doing(), None);
    let restart = run(&e, "blog", ProjectAct::RestartAll);
    assert_eq!(restart.stop, ["blog-web-1", "blog-db-1"]);
    assert_eq!(restart.start, ["blog-db-1", "blog-api-1", "blog-web-1"]);
    let pressed: Vec<(&str, Busy)> = restart
        .pressed
        .iter()
        .map(|(c, b)| (c.name.as_str(), *b))
        .collect();
    assert_eq!(
        pressed,
        [
            ("blog-db-1", Busy::Restarting),
            ("blog-api-1", Busy::Starting),
            ("blog-web-1", Busy::Restarting)
        ]
    );
    assert!(of(&e, "nope").is_none());
}

/// Only a Compose project's group carries a head of its own: a stack's tab owns its stack, the lone ones have none.
#[test]
fn only_a_compose_group_acts_as_one() {
    let page = crate::containers::containers(&blog(), true, NOW);
    let keys: Vec<(&str, bool)> = page
        .groups
        .iter()
        .map(|g| (g.key.as_str(), g.project.is_some()))
        .collect();
    assert_eq!(
        keys,
        [
            ("compose/blog", true),
            ("stack/market", false),
            ("own", false)
        ]
    );
    let hidden = crate::containers::containers(&blog(), false, NOW);
    let p = hidden.groups[0].project.as_ref().unwrap();
    assert_eq!(
        p.awake, "1 of 3 awake",
        "the stopped member counts while hidden"
    );
}

#[test]
fn removing_a_project_says_whose_and_that_compose_makes_them_again() {
    let names = vec!["blog-db-1".to_owned(), "blog-web-1".to_owned()];
    assert_eq!(
        crate::containers::remove::removing(&names, Some("blog")),
        "Removing the project blog: blog-db-1 and blog-web-1. Their volumes and images stay; Compose makes them again at its next up."
    );
    assert_eq!(
        crate::containers::remove::removing(&names[..1], None),
        "Removing blog-db-1. Its volumes and image stay."
    );
}
