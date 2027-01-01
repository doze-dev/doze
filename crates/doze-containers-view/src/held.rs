//! A container whose idle time is over and which stays awake all the same, because of its neighbours. Containers on a
//! network of their own making (a Compose project's) reach each other by name, and a sleeper is on no network: the
//! engine puts none of them to sleep while another is in use, is still within its own idle time, or has no sleep rule
//! (doze-containers' `engine/peers.rs`). Which of them it is, is read here from what the engine says of each.

use crate::Container;
use crate::top::clock;
use doze_containers_proto::control::{ContainerPhase, Sleep};
use doze_runspec::NetworkMode;

/// The networks on which `c` is found by its name.
fn networks(c: &Container) -> Vec<&str> {
    let first = match &c.request.network_mode {
        NetworkMode::Named(name) => Some(name.as_str()),
        _ => None,
    };
    let more = c.request.extra_networks.iter().map(String::as_str);
    let all = first.into_iter().chain(more);
    all.filter(|n| !matches!(*n, "bridge" | "host" | "none"))
        .collect()
}

/// The running containers that sleep and wake with `c`: those that share a network with it, directly or through
/// others. A doze stack's are its daemon's to put to sleep, so they are in no such group.
fn neighbours<'a>(c: &Container, all: &'a [Container]) -> Vec<&'a Container> {
    let mut reached = networks(c);
    if reached.is_empty() || c.owner.stack().is_some() {
        return Vec::new();
    }
    let mut left: Vec<&Container> = all
        .iter()
        .filter(|o| o.id != c.id && o.owner.stack().is_none())
        .filter(|o| !matches!(o.phase, ContainerPhase::Created | ContainerPhase::Exited))
        .collect();
    let mut found = Vec::new();
    loop {
        let (joined, rest): (Vec<_>, Vec<_>) = left
            .into_iter()
            .partition(|o| networks(o).iter().any(|n| reached.contains(n)));
        if joined.is_empty() {
            return found;
        }
        for o in &joined {
            reached.extend(networks(o));
        }
        found.extend(joined);
        left = rest;
    }
}

/// What a neighbour does to those it sleeps with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// It has no sleep rule, so they never sleep.
    Always,
    /// It is in use, or on its way up.
    InUse,
    /// Its own idle time ends then.
    Until(u64),
}

fn holds(o: &Container) -> Option<Holds> {
    match o.phase {
        // Asleep or frozen it keeps nobody up.
        ContainerPhase::Asleep | ContainerPhase::Dozing => return None,
        ContainerPhase::Waking => return Some(Holds::InUse),
        _ => {}
    }
    let Sleep::After(secs) = o.sleep else {
        return Some(Holds::Always);
    };
    if o.connections.is_some_and(|n| n > 0) {
        return Some(Holds::InUse);
    }
    let until = |since: u64| Holds::Until(since + u64::from(secs) * 1000);
    Some(o.idle_since_ms.map_or(Holds::InUse, until))
}

/// `worker-1`, `worker-1 and db-1`, `worker-1 and 2 more`.
fn named(who: &[&Container]) -> String {
    match who {
        [] => String::new(),
        [one] => one.name.clone(),
        [one, two] => format!("{} and {}", one.name, two.name),
        [one, rest @ ..] => format!("{} and {} more", one.name, rest.len()),
    }
}

/// Why `c`, which is awake and not in use, does not sleep when its own idle time ends, when that is a neighbour's
/// doing: `kept awake by hello-worker-1, which has no sleep rule`, `kept awake by db-1, which is in use`, `sleeps in
/// 4:12, with db-1`. `None`: nothing but its own rule keeps it awake.
#[must_use]
pub fn awake_by(c: &Container, all: &[Container], now_ms: u64) -> Option<String> {
    let (Sleep::After(secs), ContainerPhase::Running) = (c.sleep, c.phase) else {
        return None;
    };
    if c.connections.is_some_and(|n| n > 0) {
        return None;
    }
    let own = c.idle_since_ms? + u64::from(secs) * 1000;
    let all: Vec<(&Container, Holds)> = neighbours(c, all)
        .into_iter()
        .filter_map(|o| holds(o).map(|h| (o, h)))
        .collect();
    let those = |which: Holds| -> Vec<&Container> {
        let of = all.iter().filter(|(_, h)| *h == which);
        of.map(|(o, _)| *o).collect()
    };
    for (which, one, many) in [
        (Holds::Always, "has no sleep rule", "have no sleep rule"),
        (Holds::InUse, "is in use", "are in use"),
    ] {
        let who = those(which);
        if !who.is_empty() {
            let does = if who.len() == 1 { one } else { many };
            return Some(format!("kept awake by {}, which {does}", named(&who)));
        }
    }
    let last = all.iter().filter_map(|(o, h)| match h {
        Holds::Until(at) if *at > own.max(now_ms) => Some((*at, *o)),
        _ => None,
    });
    let (at, o) = last.max_by_key(|(at, _)| *at)?;
    let left = clock(at.saturating_sub(now_ms));
    Some(format!("sleeps in {left}, with {}", o.name))
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
