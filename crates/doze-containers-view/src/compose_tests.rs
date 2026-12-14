#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::{compose, container};
use doze_containers_proto::control::ContainerPhase;

fn member(name: &str, service: &str, phase: ContainerPhase, waits: &str) -> ContainerView {
    let mut c = container(name, phase);
    c.request
        .labels
        .insert(COMPOSE_SERVICE.into(), service.into());
    if !waits.is_empty() {
        c.request.labels.insert(DEPENDS_ON.into(), waits.into());
    }
    compose(&mut c, "blog");
    c
}

fn names(cs: &[&ContainerView]) -> Vec<String> {
    cs.iter().map(|c| c.name.clone()).collect()
}

/// web waits for api, api for db and cache: db and cache come first (in the order api names them), web last,
/// whatever order they are listed in.
#[test]
fn members_start_after_what_they_wait_for() {
    let web = member(
        "blog-web-1",
        "web",
        ContainerPhase::Exited,
        "api:service_started:false",
    );
    let api = member(
        "blog-api-1",
        "api",
        ContainerPhase::Exited,
        "db:service_healthy:true,cache:service_started:false",
    );
    let db = member("blog-db-1", "db", ContainerPhase::Exited, "");
    let cache = member("blog-cache-1", "cache", ContainerPhase::Running, "");
    let all = [&web, &api, &db, &cache];
    assert_eq!(
        names(&start_order(&all)),
        ["blog-db-1", "blog-cache-1", "blog-api-1", "blog-web-1"]
    );
    assert_eq!(
        names(&to_start(&all)),
        ["blog-db-1", "blog-api-1", "blog-web-1"],
        "the stopped ones alone, cache running already"
    );
    assert_eq!(names(&to_stop(&all)), ["blog-cache-1"]);
    assert_eq!(awake_of(&all), "1 of 4 awake");
}

/// Without the label, by name; a loop and a service the project lacks start everything all the same.
#[test]
fn no_label_a_loop_or_a_missing_service_still_starts_everything() {
    let a = member(
        "p-a-1",
        "a",
        ContainerPhase::Exited,
        "b:service_started:false",
    );
    let b = member(
        "p-b-1",
        "b",
        ContainerPhase::Exited,
        "a:service_started:false",
    );
    let c = member(
        "p-c-1",
        "c",
        ContainerPhase::Exited,
        "gone:service_started:false",
    );
    let order = names(&start_order(&[&c, &b, &a]));
    assert_eq!(order.len(), 3, "{order:?}");
    assert_eq!(order[2], "p-c-1");
    let plain = member("p-z-1", "z", ContainerPhase::Exited, "");
    let first = member("p-m-1", "m", ContainerPhase::Exited, "");
    assert_eq!(names(&start_order(&[&plain, &first])), ["p-m-1", "p-z-1"]);
}

/// Stop all stops what runs or sleeps, dependants first; asleep is not stopped, so Start all leaves it.
#[test]
fn stop_all_takes_the_sleeping_too_and_start_all_does_not() {
    let web = member(
        "blog-web-1",
        "web",
        ContainerPhase::Running,
        "db:service_started:false",
    );
    let db = member("blog-db-1", "db", ContainerPhase::Asleep, "");
    let all = [&db, &web];
    assert_eq!(names(&to_stop(&all)), ["blog-web-1", "blog-db-1"]);
    assert!(to_start(&all).is_empty());
    assert_eq!(awake_of(&all), "1 of 2 awake");
    assert_eq!(waits_for(&web), ["db"]);
    assert_eq!(service(&web), "web");
}
