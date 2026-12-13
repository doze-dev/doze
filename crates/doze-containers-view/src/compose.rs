//! A Compose project as one: how many of its members are awake, and the order they start in. The order is the one
//! Compose itself keeps, read from the `com.docker.compose.depends_on` label it writes on each member
//! (`db:service_started:false,cache:service_healthy:true`): a member starts after the services it waits for. A
//! project's Start all and Stop all act on its members one by one in this order (Stop all in reverse). Each entry's
//! condition (`service_healthy`, `service_completed_successfully`) is not waited for: a member is asked to start
//! once the engine has started the ones before it.

use std::collections::BTreeSet;

use crate::labels::COMPOSE_SERVICE;
use crate::list::{awake, switch_on};
use doze_containers_proto::control::{ContainerView, Owner};

/// Compose's label for the services a member waits for: `service:condition:restart`, comma-separated.
pub const DEPENDS_ON: &str = "com.docker.compose.depends_on";

/// The Compose service `c` runs: its owner's, else its label's, else its own name.
#[must_use]
pub fn service(c: &ContainerView) -> &str {
    match &c.owner {
        Owner::Compose {
            service: Some(s), ..
        } => s,
        _ => c
            .request
            .labels
            .get(COMPOSE_SERVICE)
            .map_or(c.name.as_str(), String::as_str),
    }
}

/// The services `c` waits for, as its label names them: each entry's service, before its condition. Nothing when
/// the label is absent (a project made by hand, or by a Compose that does not write it).
#[must_use]
pub fn waits_for(c: &ContainerView) -> Vec<&str> {
    c.request
        .labels
        .get(DEPENDS_ON)
        .map(|l| {
            l.split(',')
                .filter_map(|e| e.split(':').next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// `members` in the order Compose starts them: each after the services it waits for, the rest by name. A service
/// the project does not have is passed over, and a loop starts its members in name order rather than not at all.
#[must_use]
pub fn start_order<'a>(members: &[&'a ContainerView]) -> Vec<&'a ContainerView> {
    let mut by_name: Vec<&'a ContainerView> = members.to_vec();
    by_name.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = Vec::with_capacity(by_name.len());
    let (mut done, mut seen) = (BTreeSet::new(), BTreeSet::new());
    for c in &by_name {
        visit(c, &by_name, &mut seen, &mut done, &mut out);
    }
    out
}

fn visit<'a>(
    c: &'a ContainerView,
    all: &[&'a ContainerView],
    seen: &mut BTreeSet<&'a str>,
    done: &mut BTreeSet<&'a str>,
    out: &mut Vec<&'a ContainerView>,
) {
    if done.contains(c.name.as_str()) || !seen.insert(c.name.as_str()) {
        return;
    }
    for wanted in waits_for(c) {
        for d in all.iter().filter(|d| service(d) == wanted) {
            visit(d, all, seen, done, out);
        }
    }
    if done.insert(c.name.as_str()) {
        out.push(c);
    }
}

/// `2 of 3 awake`: how many of a project's members are awake, every member counted (the stopped ones too, shown or
/// not).
#[must_use]
pub fn awake_of(members: &[&ContainerView]) -> String {
    format!(
        "{} of {} awake",
        awake(members.iter().copied()),
        members.len()
    )
}

/// What Start all starts: the members that are stopped, in start order. A sleeping member is not stopped; a
/// connection wakes it.
#[must_use]
pub fn to_start<'a>(members: &[&'a ContainerView]) -> Vec<&'a ContainerView> {
    start_order(members)
        .into_iter()
        .filter(|c| !switch_on(c))
        .collect()
}

/// What Stop all stops: the members that are not stopped already (awake, waking or asleep), dependants first.
#[must_use]
pub fn to_stop<'a>(members: &[&'a ContainerView]) -> Vec<&'a ContainerView> {
    let mut out: Vec<&ContainerView> = start_order(members)
        .into_iter()
        .filter(|c| switch_on(c))
        .collect();
    out.reverse();
    out
}

#[cfg(test)]
#[path = "compose_tests.rs"]
mod tests;
