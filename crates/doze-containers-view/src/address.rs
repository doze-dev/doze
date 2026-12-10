//! How a container is reached, as every surface says it (`docs/containers/addresses.md`): its `.doze` name, alone for
//! a web server (http and https by name go through doze's front door, which finds the web port), else with the
//! container's own port (`db.containers.doze:5432`, never 80: the name answers on each port the container exposes or
//! publishes). Without a name, the published host port (`localhost:15432`). A published port is not the address: it
//! is said on its own (`localhost:18480 → 80`), and a port the engine picked is never said.

use crate::container;
use crate::names::{self, NO_FRONT_DOOR};
use doze_containers_proto::control::ContainerView;

/// The ports that are the front door's at every name: http and https by name.
const FRONT_DOOR: [u16; 2] = [80, 443];

/// Said beside an address with no `.doze` name.
pub const NO_NAME: &str = "no .doze name: reached by its published port";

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

/// What an image is known to be, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A web server: http by name.
    Web,
    /// A database or cache with a client of its own, and that client's line.
    Client(Client),
    /// Not known.
    Other,
}

/// A command-line client a known image is reached with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    Psql,
    Mysql,
    RedisCli,
    ValkeyCli,
    Mongosh,
}

impl Client {
    /// The line that connects to `host`:`port`.
    #[must_use]
    pub fn line(self, host: &str, port: u16) -> String {
        match self {
            Client::Psql => format!("psql -h {host} -p {port} -U postgres"),
            Client::Mysql => format!("mysql -h {host} -P {port} -u root -p"),
            Client::RedisCli => format!("redis-cli -h {host} -p {port}"),
            Client::ValkeyCli => format!("valkey-cli -h {host} -p {port}"),
            Client::Mongosh => format!("mongosh --host {host} --port {port}"),
        }
    }
}

/// What `image` is known to be: its repository's last part, without registry, tag or digest (`postgres:17`,
/// `docker.io/library/redis`, `bitnami/postgresql@sha256:…`).
#[must_use]
pub fn kind(image: &str) -> Kind {
    let name = image.split('@').next().unwrap_or(image);
    let last = name.rsplit('/').next().unwrap_or(name);
    let repo = last.split(':').next().unwrap_or(last).to_ascii_lowercase();
    match repo.as_str() {
        "nginx" | "httpd" | "caddy" | "traefik" | "apache" | "nginx-unprivileged" | "openresty" => {
            Kind::Web
        }
        "postgres" | "postgresql" | "postgis" | "timescaledb" | "pgvector" => {
            Kind::Client(Client::Psql)
        }
        "mysql" | "mariadb" | "percona" | "percona-server" => Kind::Client(Client::Mysql),
        "redis" | "redis-stack-server" | "keydb" | "kvrocks" | "dragonfly" => {
            Kind::Client(Client::RedisCli)
        }
        "valkey" => Kind::Client(Client::ValkeyCli),
        "mongo" | "mongodb" | "mongodb-community-server" => Kind::Client(Client::Mongosh),
        _ => Kind::Other,
    }
}

/// The container's own TCP ports its name answers on, ascending: what the engine says (`names[].ports`) and the
/// request's (`--expose`, each published port's container side), never the front door's 80 and 443.
#[must_use]
pub fn own_ports(c: &ContainerView) -> Vec<u16> {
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
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// Whether it is a web server: the engine found or was told its web port, it serves 80 or 443, or its image is a
/// known web server. A known database never is.
#[must_use]
pub fn is_web(c: &ContainerView) -> bool {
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
fn primary(c: &ContainerView, ports: &[u16]) -> Option<u16> {
    container::ports(c)
        .iter()
        .filter(|p| p.proto == "tcp")
        .map(|p| p.container)
        .find(|p| ports.contains(p))
        .or_else(|| ports.first().copied())
}

/// The first published TCP port with a fixed host side, preferring the one to `want`.
fn host_port(c: &ContainerView, want: &[u16]) -> Option<u16> {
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

/// The labels a doze stack puts on the containers it makes (doze-daemon's `container::request`).
const STACK_LABEL: &str = "dev.doze.stack";
const BLOCK_LABEL: &str = "dev.doze.block";

/// A stack's container and the name its stack fronts it by (`mail.post.doze`): the stack fronts its port as http
/// through the front door, and the port it publishes is the stack's own plumbing on 127.0.0.1 (picked at random),
/// never an address. `None` for a container no stack made.
fn of_stack(c: &ContainerView) -> Option<String> {
    let labels = &c.request.labels;
    let stack = c
        .stack
        .as_deref()
        .or(labels.get(STACK_LABEL).map(String::as_str))?;
    let block = labels.get(BLOCK_LABEL)?;
    Some(format!("{}.{stack}.doze", block.to_ascii_lowercase()))
}

/// Whether a stack made it: its published ports are the stack's plumbing, not the person's.
#[must_use]
pub fn is_stacks(c: &ContainerView) -> bool {
    c.stack.is_some() || c.request.labels.contains_key(STACK_LABEL)
}

/// A stack's container: its stack's name while its stack fronts it (it has a port or a name the engine reports, and
/// the front door is held), else
/// nothing (names off: the stack's own port on 127.0.0.1, which the engine does not know).
fn stacks(c: &ContainerView, fronted: bool) -> Option<Address> {
    let fronts = c.hostname.is_some() || !c.request.ports.is_empty();
    let host = c.hostname.clone().or_else(|| of_stack(c))?;
    (fronted && fronts).then(|| Address {
        copy: format!("http://{host}"),
        web: true,
        at: None,
        more: Vec::new(),
        note: None,
        shown: host,
    })
}

/// How `c` is reached; `fronted`: a doze program holds the front door here (the Doze app, or a stack that is up).
/// `None`: it has no name and publishes no fixed port, so nothing on this machine reaches it.
#[must_use]
pub fn of(c: &ContainerView, fronted: bool) -> Option<Address> {
    if is_stacks(c) {
        return stacks(c, fronted);
    }
    let web = is_web(c);
    let ports = own_ports(c);
    let Some(host) = names::name_of(c) else {
        let hp = host_port(c, &FRONT_DOOR)?;
        let shown = format!("localhost:{hp}");
        return Some(Address {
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
            note: Some(NO_NAME),
            shown,
        });
    };
    let at = |p: u16| format!("{host}:{p}");
    if web {
        let scheme = if c.names.iter().any(|n| n.host == host && n.https) {
            "https"
        } else {
            "http"
        };
        let (shown, note) = match (fronted, host_port(c, &FRONT_DOOR)) {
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
pub fn published(c: &ContainerView) -> Vec<String> {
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
pub fn connect(c: &ContainerView, a: &Address) -> Option<String> {
    let (host, port) = a.at.as_ref()?;
    Some(match kind(&c.image) {
        Kind::Client(client) => client.line(host, *port),
        Kind::Web | Kind::Other => format!("nc -vz {host} {port}"),
    })
}

#[cfg(test)]
#[path = "address_tests.rs"]
mod tests;
