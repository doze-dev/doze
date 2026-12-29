use super::*;
use crate::container::tests::container;

const NOW: u64 = 1_796_576_400_000;

/// An awake container on network `net`, with a rule of `rule` seconds (0: none), idle for `idle` seconds.
fn on(name: &str, net: &str, rule: u32, idle: u64) -> Container {
    let mut c = container(name, ContainerPhase::Running);
    c.request.network_mode = NetworkMode::Named(net.to_owned());
    if rule > 0 {
        c.sleep = Sleep::After(rule);
        c.idle_since_ms = Some(NOW - idle * 1000);
    }
    c
}

fn said(all: &[Container]) -> Option<String> {
    awake_by(&all[0], all, NOW)
}

#[test]
fn a_neighbour_with_no_rule_keeps_it_awake_by_name() {
    let web = on("web-1", "shop", 15, 24);
    let all = [web.clone(), on("worker-1", "shop", 0, 0)];
    let by = "kept awake by worker-1, which has no sleep rule";
    assert_eq!(said(&all).as_deref(), Some(by));
    // Said from the start: it would not sleep at the end of the countdown either.
    let early = [on("web-1", "shop", 15, 3), on("worker-1", "shop", 0, 0)];
    assert_eq!(said(&early).as_deref(), Some(by));
    // Two are named, of more the rest is counted.
    let mut all = vec![web, on("worker-1", "shop", 0, 0), on("db-1", "shop", 0, 0)];
    let two = "kept awake by worker-1 and db-1, which have no sleep rule";
    assert_eq!(said(&all).as_deref(), Some(two));
    all.push(on("mail-1", "shop", 0, 0));
    let more = "kept awake by worker-1 and 2 more, which have no sleep rule";
    assert_eq!(said(&all).as_deref(), Some(more));
}

#[test]
fn a_neighbour_in_use_and_one_still_within_its_time_are_said_as_such() {
    let web = on("web-1", "shop", 15, 24);
    let mut db = on("db-1", "shop", 60, 0);
    db.connections = Some(2);
    let in_use = "kept awake by db-1, which is in use";
    assert_eq!(said(&[web.clone(), db]).as_deref(), Some(in_use));
    let db = on("db-1", "shop", 60, 30);
    let later = "sleeps in 0:30, with db-1";
    assert_eq!(said(&[web.clone(), db]).as_deref(), Some(later));
    // One whose time is over too, and one that sleeps already, keep nobody up.
    let over = on("db-1", "shop", 60, 90);
    let mut asleep = on("mail-1", "shop", 60, 0);
    asleep.phase = ContainerPhase::Asleep;
    assert_eq!(said(&[web, over, asleep]), None);
}

#[test]
fn only_those_it_can_reach_by_name_count() {
    let web = on("web-1", "shop", 15, 24);
    let mut own = container("alone", ContainerPhase::Running);
    let elsewhere = on("other-1", "blog", 0, 0);
    let mut stopped = on("job-1", "shop", 0, 0);
    stopped.phase = ContainerPhase::Exited;
    let mut stack = on("market-db", "shop", 0, 0);
    crate::container::tests::stack(&mut stack, "market");
    let all = [web.clone(), own.clone(), elsewhere, stopped, stack];
    assert_eq!(said(&all), None);
    // Joined through a third.
    let mut between = on("proxy-1", "shop", 15, 24);
    between.request.extra_networks = vec!["edge".into()];
    let all = [web, between, on("far-1", "edge", 0, 0)];
    let far = "kept awake by far-1, which has no sleep rule";
    assert_eq!(said(&all).as_deref(), Some(far));
    // The default bridge has no names.
    own.sleep = Sleep::After(15);
    own.idle_since_ms = Some(NOW - 60_000);
    let beside = container("beside", ContainerPhase::Running);
    assert_eq!(said(&[own, beside]), None);
}
