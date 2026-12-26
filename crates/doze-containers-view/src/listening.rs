//! The ports a container listens on, as the engine last learned them from the guest agent
//! (`Container::listening`), each with how it is reached from this machine: "Listening on 3000 — reach it at
//! api.blog.containers.doze:3000".
//!
//! Where a port is reached is not guessed from its number. It is reached at the container's `.doze` name when the
//! engine says the name answers on it (`names[].ports`, or the request's exposed and published ports, which the name
//! answers on: [`address::own_ports`]); by `http://` and the name when it is the web port the front door found, or the
//! front door's 80 or 443 of a web server, while the front door is held; where names do not
//! work, only its published ports count; at `localhost` when it is
//! published with a fixed host port. Otherwise it is said plainly that nothing on this machine reaches it, and what
//! would. Nothing here offers to publish a port: the engine has no operation that publishes one on a running
//! container. An engine that does not send the list (an older one) shows nothing.
//!
//! A port it listens on its loopback alone (`Container::loopback_only`) is listed too, saying that only the
//! container reaches it and how the server is started on every address ([`crate::loopback`]): "Listening on 5173
//! inside the container only (127.0.0.1): nothing outside it reaches this. Start the server on 0.0.0.0 (for Vite,
//! --host)."

use crate::Container;
use crate::Here;
use crate::address::{self, FRONT_DOOR};
use crate::container;
use crate::loopback;
use crate::names;
use crate::page::Fact;
use doze_containers_proto::control::ContainerPhase;
use doze_order::Order;

/// Who holds doze's front door, as [`names::NO_FRONT_DOOR`] says it.
const FRONT_DOOR_HOLDERS: &str = "doze's network helper, the Doze app, or a stack that is up";

/// The most ports a page lists; the rest are counted.
pub const SHOWN_MOST: usize = 8;

/// The key of each row on a page.
pub const KEY: &str = "Listening on";

/// One listening port and where it is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    /// The container's port.
    pub port: u16,
    /// Where it is reached from this machine, as typed (`api.blog.containers.doze:3000`, `http://web.containers.doze`,
    /// `localhost:18080`); `None`: nothing here reaches it.
    pub at: Option<String>,
    /// Said when nothing reaches it: why, and what would.
    pub why_not: Option<String>,
    /// It listens on the container's loopback alone.
    pub loopback: bool,
}

impl Listen {
    /// The sentence: `Listening on 3000 — reach it at api.blog.containers.doze:3000`.
    #[must_use]
    pub fn line(&self) -> String {
        let dash = if self.loopback { "" } else { " —" };
        format!("Listening on {}{dash} {}", self.port, self.said())
    }

    /// What follows the port: `reach it at …`, or why nothing does.
    #[must_use]
    pub fn said(&self) -> String {
        match (&self.at, &self.why_not) {
            (Some(at), _) => format!("reach it at {at}"),
            (None, Some(why)) => why.clone(),
            (None, None) => "nothing on this machine reaches it".to_owned(),
        }
    }
}

/// Its listening ports, lowest first, each with where it is reached; `None` when the engine did not say (an older
/// engine, before its first look, or a container that is not up or asleep), so a surface shows nothing.
#[must_use]
pub fn of(c: &Container, here: Here) -> Option<Vec<Listen>> {
    let up = matches!(
        c.phase,
        ContainerPhase::Running
            | ContainerPhase::Dozing
            | ContainerPhase::Waking
            | ContainerPhase::Asleep
    );
    let ports = c.listening.as_ref().filter(|_| up)?;
    let mut out: Vec<Listen> = ports
        .iter()
        .map(|p| {
            let at = reached_at(c, *p, here);
            Listen {
                port: *p,
                why_not: at.is_none().then(|| why_not(c, *p, here)),
                at,
                loopback: false,
            }
        })
        .collect();
    let alone = c
        .loopback_only
        .iter()
        .flatten()
        .filter(|p| !ports.contains(p));
    out.extend(alone.map(|p| Listen {
        port: *p,
        at: None,
        why_not: Some(loopback::said(c, *p)),
        loopback: true,
    }));
    out.order_by_key(|l| l.port);
    out.dedup_by_key(|l| l.port);
    Some(out)
}

/// Where `port` is reached from this machine, if anywhere.
fn reached_at(c: &Container, port: u16, here: Here) -> Option<String> {
    if address::is_stacks(c) {
        // A stack's published ports are its own plumbing: only the port it serves is reached, at its address.
        return (address::stack_port(c) == Some(port))
            .then(|| address::of(c, here).map(|a| a.copy))
            .flatten();
    }
    if let Some(host) = names::usable(c, here) {
        let named = c.names.iter().find(|n| n.host == host);
        let found = named.and_then(|n| n.port) == Some(port);
        let https = named.is_some_and(|n| n.https) || port == 443;
        let front = FRONT_DOOR.contains(&port) && address::is_web(c);
        if here.fronted() && (found || front) {
            let scheme = if https { "https" } else { "http" };
            return Some(format!("{scheme}://{host}"));
        }
        if address::own_ports(c).contains(&port) {
            return Some(format!("{host}:{port}"));
        }
    }
    container::ports(c)
        .into_iter()
        .find(|p| p.proto == "tcp" && p.container == port)
        .and_then(|p| p.host)
        .map(|h| format!("localhost:{h}"))
}

/// Why nothing reaches `port`, and what would.
fn why_not(c: &Container, port: u16, here: Here) -> String {
    if address::is_stacks(c) {
        return "not reached from this machine: its stack serves another port".to_owned();
    }
    if names::name_of(c).is_some() && !here.named() {
        return format!(
            "not reached from this machine: {}, and it is not published (-p {port} when you make it)",
            names::NOT_HERE
        );
    }
    if let Some(host) = names::name_of(c) {
        let found = c
            .names
            .iter()
            .any(|n| n.host == host && n.port == Some(port));
        if !here.fronted() && (found || (FRONT_DOOR.contains(&port) && address::is_web(c))) {
            return format!(
                "not reached now: http by name needs doze's front door ({})",
                FRONT_DOOR_HOLDERS
            );
        }
        if FRONT_DOOR.contains(&port) {
            return "not reached from this machine: its name's port 80 and 443 are doze's front door".to_owned();
        }
        return format!(
            "not reached from this machine: not exposed (--expose {port} when you make it)"
        );
    }
    format!(
        "not reached from this machine: no .doze name, not published (-p {port} when you make it)"
    )
}

/// The page's rows: one per port, at most [`SHOWN_MOST`] and a count of the rest; for a container that listens on
/// nothing, one row that says so. Asleep, the list is the one from before it slept, and each row says so.
#[must_use]
pub fn facts(c: &Container, here: Here) -> Vec<Fact> {
    let Some(all) = of(c, here) else {
        return Vec::new();
    };
    let before = if c.phase == ContainerPhase::Asleep {
        " · before it slept"
    } else {
        ""
    };
    if all.is_empty() {
        // An engine that says what is on loopback has looked there too; an older one has not.
        let note = if c.loopback_only.is_some() {
            "nothing listens on it"
        } else {
            "nothing listens on its interfaces (a server on 127.0.0.1 alone is not reached from outside)"
        };
        return vec![row("no port", format!("{note}{before}"), None)];
    }
    let mut out: Vec<Fact> = all
        .iter()
        .take(SHOWN_MOST)
        .map(|l| {
            row(
                &l.port.to_string(),
                format!("{}{before}", l.said()),
                l.at.clone(),
            )
        })
        .collect();
    if all.len() > SHOWN_MOST {
        let rest = all.len() - SHOWN_MOST;
        out.push(row(&format!("{rest} more"), String::new(), None));
    }
    out
}

fn row(v: &str, note: String, copy: Option<String>) -> Fact {
    Fact {
        k: KEY,
        v: v.to_owned(),
        note,
        mono: copy.is_some(),
        copy: copy.unwrap_or_default(),
    }
}

#[cfg(test)]
#[path = "listening_tests.rs"]
mod tests;
