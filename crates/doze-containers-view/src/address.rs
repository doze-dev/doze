//! How a container is reached, as every surface says it (`docs/containers/addresses.md`): its `.doze` name, alone for
//! a web server (http and https by name go through doze's front door, which finds the web port), else with the
//! container's own port (`db.containers.doze:5432`, never 80: the name answers on each port the container exposes or
//! publishes). Without a name, the published host port (`localhost:15432`). A published port is not the address: it
//! is said on its own (`localhost:18480 → 80`), and a port the engine picked is never said.

use crate::Container;
use crate::Here;
use crate::container;
use crate::names::{self, NO_FRONT_DOOR};
use doze_order::Order;

/// The ports that are the front door's at every name: http and https by name.
pub(crate) const FRONT_DOOR: [u16; 2] = [80, 443];

/// Said beside an address with no `.doze` name.
pub const NO_NAME: &str = "no .doze name: reached by its published port";

/// Said for a stack's container whose address is not known here: the engine knows only the container's own
/// port, so it is the stack's doze that says it.
pub const NAMES_OFF: &str = "with names off, `doze status` in the project says the port";

/// How a container is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// What every surface shows: `web.containers.doze`, `db.containers.doze:5432`, `localhost:15432`.
    pub shown: String,
    /// What a copy puts on the clipboard and what opening it opens: a web address with its scheme
    /// (`http://web.containers.doze`), anything else as shown.
    pub copy: String,
    /// A browser opens it.
    pub web: bool,
    /// Its host and port, when a client connects to a port (not a web address): for the connect hint.
    pub at: Option<(String, u16)>,
    /// Its other ports at the same name: `api.shop.containers.doze:9090`.
    pub more: Vec<String>,
    /// Said beside it when it needs a word: nothing holds the front door, or it has no name.
    pub note: Option<&'static str>,
}

pub use doze_runspec::known::{Client, Kind, kind};

/// The container's own TCP ports its name answers on, ascending: what the engine says (`names[].ports`) and the
/// request's (`--expose`, each published port's container side), never the front door's 80 and 443.
#[must_use]
pub fn own_ports(c: &Container) -> Vec<u16> {
    let host = names::name_of(c);
    let said = c
        .names
        .iter()
        .filter(|n| Some(n.host.as_str()) == host)
        .flat_map(|n| n.ports.iter().copied());
    let exposed = c.request.expose.iter().filter_map(|e| {
        let (port, proto) = e.split_once('/').unwrap_or((e, "tcp"));
        (proto == "tcp").then(|| port.parse::<u16>().ok()).flatten()
    });
    let published = container::ports(c)
        .into_iter()
        .filter(|p| p.proto == "tcp")
        .map(|p| p.container);
    let mut ports: Vec<u16> = said
        .chain(exposed)
        .chain(published)
        .filter(|p| !FRONT_DOOR.contains(p))
        .collect();
    ports.order();
    ports.dedup();
    ports
}

/// Whether it is a web server: the engine found or was told its web port, it serves 80 or 443, or its image is a
/// known web server. A known database never is.
#[must_use]
pub fn is_web(c: &Container) -> bool {
    match kind(&c.image) {
        Kind::Client(_) => false,
        Kind::Web => true,
        Kind::Other => {
            c.names
                .iter()
                .any(|n| n.refused.is_none() && n.port.is_some())
                || container::ports(c)
                    .iter()
                    .any(|p| FRONT_DOOR.contains(&p.container))
                || c.request.expose.iter().any(|e| {
                    let port = e.split('/').next().unwrap_or(e);
                    FRONT_DOOR.iter().any(|f| f.to_string() == port)
                })
        }
    }
}

/// Its primary port: a published one first (the person asked for it), else the lowest it exposes.
fn primary(c: &Container, ports: &[u16]) -> Option<u16> {
    container::ports(c)
        .iter()
        .filter(|p| p.proto == "tcp")
        .map(|p| p.container)
        .find(|p| ports.contains(p))
        .or_else(|| ports.first().copied())
}

/// The first published TCP port with a fixed host side, preferring the one to `want`.
fn host_port(c: &Container, want: &[u16]) -> Option<u16> {
    let fixed: Vec<container::Port> = container::ports(c)
        .into_iter()
        .filter(|p| p.proto == "tcp" && p.host.is_some())
        .collect();
    fixed
        .iter()
        .find(|p| want.contains(&p.container))
        .or_else(|| fixed.first())
        .and_then(|p| p.host)
}

/// The port the stack serves it on; absent on a container made before the label.
use doze_containers_proto::labels::PORT as PORT_LABEL;

/// A stack's container and the name its stack fronts it by (`mail.post.doze`): the stack fronts its port as http
/// through the front door, and the port it publishes is the stack's own plumbing on 127.0.0.1 (picked at random),
/// never an address. `None` for a container no stack made.
fn of_stack(c: &Container) -> Option<String> {
    let doze_containers_proto::control::Owner::DozeStack {
        stack,
        block: Some(block),
    } = &c.owner
    else {
        return None;
    };
    Some(format!("{}.{stack}.doze", block.to_ascii_lowercase()))
}

/// Whether a stack made it: its published ports are the stack's plumbing, not the person's.
#[must_use]
pub fn is_stacks(c: &Container) -> bool {
    c.owner.stack().is_some()
}

/// A stack's container: its stack's name, alone for http (the stack fronts it through the front door), with the
/// stack's port for a known database or cache (served as TCP: `pg.shop.doze:5432`). With the front door not held
/// (the stack's names off), the port of this machine that the stack said it serves it on (`localhost:28918`), else
/// nothing: the port its label has is the container's own, and the one the engine publishes is the stack's plumbing.
fn stacks(c: &Container, here: Here) -> Option<Address> {
    let port = stack_port(c);
    let web = !matches!(kind(&c.image), Kind::Client(_));
    if let Some(p) = c.told.port {
        return Some(at_port("localhost", p, web, None));
    }
    let named = c.hostname.clone().or_else(|| of_stack(c));
    let host = match named {
        Some(h) if here.fronted() && (c.hostname.is_some() || port.is_some()) => h,
        _ => return None,
    };
    Some(match (web, port) {
        (false, Some(p)) => at_port(&host, p, false, None),
        _ => Address {
            copy: format!("http://{host}"),
            web: true,
            at: None,
            more: Vec::new(),
            note: None,
            shown: host,
        },
    })
}

/// Whether `c` is a stack's, with a port the stack serves, and nothing here knows where on this machine that is.
#[must_use]
pub fn unsaid(c: &Container, here: Here) -> bool {
    is_stacks(c) && stack_port(c).is_some() && of(c, here).is_none()
}

/// The port of `address` when it is one of this machine's own (`127.0.0.1:28918`): what a doze with names off says.
#[must_use]
pub fn here(address: &str) -> Option<u16> {
    let (host, port) = address.rsplit_once(':')?;
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
        .then(|| port.parse().ok())
        .flatten()
}

/// The container port a stack serves its container on: its label's, else the first it publishes.
pub(crate) fn stack_port(c: &Container) -> Option<u16> {
    c.request
        .labels
        .get(PORT_LABEL)
        .and_then(|p| p.parse::<u16>().ok())
        .or_else(|| container::ports(c).first().map(|p| p.container))
}

/// The address `host`:`port`, copied with its scheme when it is web.
fn at_port(host: &str, port: u16, web: bool, note: Option<&'static str>) -> Address {
    let shown = format!("{host}:{port}");
    Address {
        copy: if web {
            format!("http://{shown}")
        } else {
            shown.clone()
        },
        web,
        at: (!web).then(|| (host.to_owned(), port)),
        more: Vec::new(),
        note,
        shown,
    }
}

/// How `c` is reached; `here`: how far a name gets on this machine (the Doze app, or a stack that is up).
/// `None`: it has no name and publishes no fixed port, so nothing on this machine reaches it. Its other addresses
/// (`more`) never repeat the one shown, nor each other: a published host port that is also its own port (nginx at
/// `-p 8080:8080`, nothing holding the front door) is said once.
#[must_use]
pub fn of(c: &Container, here: Here) -> Option<Address> {
    reach(c, here).map(|mut a| {
        let mut seen = vec![same(&a.shown)];
        a.more.retain(|m| {
            let key = same(m);
            let fresh = !seen.contains(&key);
            seen.push(key);
            fresh
        });
        a
    })
}

/// An address as it is compared: no scheme, no root dot after the host, any case (`HTTP://Web.containers.doze.` is
/// `web.containers.doze`).
fn same(address: &str) -> String {
    let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
    let (host, port) = bare.rsplit_once(':').map_or((bare, ""), |(h, p)| (h, p));
    let host = host.strip_suffix('.').unwrap_or(host);
    let port = if port.is_empty() {
        String::new()
    } else {
        format!(":{port}")
    };
    format!("{host}{port}").to_ascii_lowercase()
}

/// [`of`] before its other addresses are made distinct.
fn reach(c: &Container, here: Here) -> Option<Address> {
    if is_stacks(c) {
        return stacks(c, here);
    }
    let web = is_web(c);
    let ports = own_ports(c);
    let Some(host) = names::usable(c, here) else {
        return at_localhost(c, here, web);
    };
    let at = |p: u16| format!("{host}:{p}");
    if web {
        let scheme = if c.names.iter().any(|n| n.host == host && n.https) {
            "https"
        } else {
            "http"
        };
        let (shown, note) = match (here.fronted(), host_port(c, &FRONT_DOOR)) {
            (true, _) => (host.to_owned(), None),
            (false, Some(hp)) => (at(hp), None),
            (false, None) => (host.to_owned(), Some(NO_FRONT_DOOR)),
        };
        let found = c.names.iter().find(|n| n.host == host).and_then(|n| n.port);
        return Some(Address {
            copy: format!("{scheme}://{shown}"),
            web,
            at: None,
            more: ports
                .iter()
                .filter(|p| Some(**p) != found)
                .map(|p| at(*p))
                .collect(),
            note,
            shown,
        });
    }
    let first = primary(c, &ports);
    let shown = first.map_or_else(|| host.to_owned(), at);
    Some(Address {
        copy: shown.clone(),
        web,
        at: first.map(|p| (host.to_owned(), p)),
        more: ports
            .iter()
            .filter(|p| Some(**p) != first)
            .map(|p| at(*p))
            .collect(),
        note: None,
        shown,
    })
}

/// The address of a container with no name to use here: its published port on localhost, and nothing without one.
fn at_localhost(c: &Container, here: Here, web: bool) -> Option<Address> {
    let hp = host_port(c, &FRONT_DOOR)?;
    let shown = format!("localhost:{hp}");
    Some(Address {
        copy: if web {
            format!("http://{shown}")
        } else {
            shown.clone()
        },
        web,
        at: (!web).then(|| ("localhost".to_owned(), hp)),
        more: container::ports(c)
            .iter()
            .filter(|p| p.proto == "tcp")
            .filter_map(|p| p.host)
            .filter(|p| *p != hp)
            .map(|p| format!("localhost:{p}"))
            .collect(),
        note: Some(match names::name_of(c) {
            Some(_) if here.named() => names::STARTED_BEFORE,
            Some(_) => names::NOT_HERE,
            None => NO_NAME,
        }),
        shown,
    })
}

/// A table's cell: the address, `+1` for each other port; `-` when nothing reaches it.
#[must_use]
pub fn cell(a: Option<&Address>) -> String {
    match a {
        None => "-".to_owned(),
        Some(a) if a.more.is_empty() => a.shown.clone(),
        Some(a) => format!("{} +{}", a.shown, a.more.len()),
    }
}

/// The cell cut for a narrow window: the name's zone gives way (`db…:5432`), never the port; an address with no name
/// keeps its port alone (`:8080`).
#[must_use]
pub fn narrow(cell: &str) -> String {
    let (head, port) = match cell.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() => (h, format!(":{p}")),
        _ => (cell, String::new()),
    };
    match head.split_once('.') {
        _ if head == "localhost" => port,
        Some((label, _)) => format!("{label}…{port}"),
        None => cell.to_owned(),
    }
}

/// Each published port with a fixed host side, this machine's port then the container's: `localhost:18480 → 80`,
/// `localhost:5353 → 53/udp`. A port the engine picked is left out: it changes at every start.
#[must_use]
pub fn published(c: &Container) -> Vec<String> {
    if is_stacks(c) {
        return Vec::new();
    }
    container::ports(c)
        .into_iter()
        .filter_map(|p| {
            let host = p.host?;
            let proto = if p.proto == "tcp" {
                String::new()
            } else {
                format!("/{}", p.proto)
            };
            Some(format!("localhost:{host} → {}{proto}", p.container))
        })
        .collect()
}

/// How to connect to a container that is not a web server: its image's own client when it is known
/// (`psql -h db.containers.doze -p 5432 -U postgres`), else `nc -vz db.containers.doze 5432`; `None` for a web
/// server and when no port is known.
#[must_use]
pub fn connect(c: &Container, a: &Address) -> Option<String> {
    let (host, port) = a.at.as_ref()?;
    Some(match kind(&c.image) {
        Kind::Client(client) => client.line(host, *port),
        Kind::Web | Kind::Other => format!("nc -vz {host} {port}"),
    })
}

#[cfg(test)]
#[path = "address_tests.rs"]
mod tests;
