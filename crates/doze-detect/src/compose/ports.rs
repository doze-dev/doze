//! A Compose service's ports. A `container` block has one port that is reached from outside; the others are said.

use super::interpolate::Value;
use crate::recipes::Recipe;
use crate::yaml::Node;
use std::collections::{BTreeMap, BTreeSet};

/// The ports taken on this machine by the blocks so far.
#[derive(Debug, Default)]
pub(crate) struct Taken(BTreeSet<u16>);

impl Taken {
    /// `want` when it is free and any program may listen on it, else a free one near it.
    pub(crate) fn take(&mut self, want: u16) -> u16 {
        let from = if want < 1024 { want + 8000 } else { want };
        let port = (from..=u16::MAX)
            .find(|p| !self.0.contains(p))
            .unwrap_or(from);
        self.0.insert(port);
        port
    }

    pub(crate) fn hold(&mut self, port: u16) {
        self.0.insert(port);
    }
}

/// One entry of `ports`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    inside: u16,
    /// 0 when Compose is left to choose.
    host: u16,
    udp: bool,
}

/// The port a block has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Port {
    pub(super) inside: u16,
    /// 0 when it is `inside`.
    pub(super) host: u16,
    pub(super) udp: bool,
    pub(super) remarks: Vec<String>,
}

/// `[address:][host:]inside[/protocol]`.
fn short(text: &str) -> Option<Entry> {
    let (ports, protocol) = text.split_once('/').unwrap_or((text, "tcp"));
    let mut parts = ports.rsplit(':');
    let inside = parts.next()?.parse().ok().filter(|p| *p > 0)?;
    let host = match parts.next() {
        None | Some("") => 0,
        Some(h) => h.parse().ok()?,
    };
    Some(Entry {
        inside,
        host,
        udp: protocol == "udp",
    })
}

fn entry(node: &Node, dotenv: &BTreeMap<String, String>) -> Option<Entry> {
    let read = |n: &Node| n.text().and_then(|t| Value::read(t).resolve(dotenv));
    if let Some(text) = read(node) {
        return short(&text);
    }
    let number = |key: &str| node.get(key).and_then(read);
    Some(Entry {
        inside: number("target")?.parse().ok().filter(|p| *p > 0)?,
        host: match number("published") {
            Some(h) => h.parse().ok()?,
            None => 0,
        },
        udp: node.get("protocol").and_then(Node::text) == Some("udp"),
    })
}

/// How an entry reads in a remark.
fn shown(node: &Node) -> String {
    let field = |k: &str| node.get(k).and_then(Node::text).unwrap_or("?").to_owned();
    node.text().map_or_else(
        || format!("{}:{}", field("published"), field("target")),
        str::to_owned,
    )
}

/// The port of `service`: the recipe's when it is among those published, else the first TCP one, else the first.
pub(super) fn of(
    service: &Node,
    recipe: Option<&Recipe>,
    dotenv: &BTreeMap<String, String>,
    taken: &mut Taken,
) -> Port {
    let mut port = Port::default();
    let list = |key: &str| service.get(key).map(Node::items).unwrap_or_default();
    let mut found = Vec::new();
    for node in list("ports") {
        match entry(node, dotenv) {
            Some(e) => found.push(e),
            None => port.remarks.push(format!(
                "port {} is not carried over: doze reads one number, not a range or a variable nothing sets",
                shown(node)
            )),
        }
    }
    let exposed = list("expose").into_iter().filter_map(|n| entry(n, dotenv));
    let usual = recipe.map_or(0, |r| r.port);
    if found.is_empty() {
        let mut exposed: Vec<Entry> = exposed.collect();
        exposed.sort_by_key(|e| e.inside != usual);
        found.extend(exposed.into_iter().next());
    }
    if found.is_empty() && usual > 0 {
        found.push(Entry {
            inside: usual,
            host: 0,
            udp: false,
        });
    }
    let main = found
        .iter()
        .find(|e| e.inside == usual && !e.udp)
        .or_else(|| found.iter().find(|e| !e.udp))
        .or(found.first())
        .cloned();
    let Some(main) = main else {
        return port;
    };
    for other in found.iter().filter(|e| **e != main) {
        let protocol = if other.udp { "/udp" } else { "" };
        port.remarks.push(format!(
            "port {}{protocol} is not reached from outside: a container has one port here, and it is {}",
            other.inside, main.inside
        ));
    }
    let want = if main.host > 0 {
        main.host
    } else {
        main.inside
    };
    let host = taken.take(want);
    if host != want {
        let why = if want < 1024 {
            "a port below 1024 needs an administrator"
        } else {
            "another block has it"
        };
        port.remarks
            .push(format!("on this machine it is {host}, not {want}: {why}"));
    }
    port.inside = main.inside;
    port.udp = main.udp;
    port.host = if host == main.inside { 0 } else { host };
    port
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(ports: &str, recipe: Option<&str>) -> (u16, u16, bool, usize) {
        let n = crate::yaml::read(ports).unwrap();
        let r = recipe.and_then(crate::recipes::recipe);
        let p = of(&n, r, &BTreeMap::new(), &mut Taken::default());
        (p.inside, p.host, p.udp, p.remarks.len())
    }

    #[test]
    fn every_way_to_write_a_port() {
        for (text, recipe, want) in [
            ("ports: ['5432:5432']", None, (5432, 0, false, 0)),
            (
                "ports: ['127.0.0.1:5433:5432/tcp']",
                None,
                (5432, 5433, false, 0),
            ),
            ("ports: [6379]", None, (6379, 0, false, 0)),
            ("ports: ['${P:-5500}:5432']", None, (5432, 5500, false, 0)),
            (
                "ports: [{target: 80, published: 8080}]",
                None,
                (80, 8080, false, 0),
            ),
            ("ports: ['80:80']", None, (80, 8080, false, 1)),
            ("ports: ['53:53/udp']", None, (53, 8053, true, 1)),
            ("ports: ['3000-3005:3000-3005']", None, (0, 0, false, 1)),
            (
                "ports: ['15672:15672', '5672:5672']",
                Some("rabbitmq"),
                (5672, 0, false, 1),
            ),
            ("expose: [9000, 6379]", Some("redis"), (6379, 0, false, 0)),
            ("image: x", Some("redis"), (6379, 0, false, 0)),
            ("image: x", None, (0, 0, false, 0)),
        ] {
            assert_eq!(read(text, recipe), want, "{text}");
        }
    }

    #[test]
    fn two_blocks_never_have_one_port() {
        let mut t = Taken::default();
        t.hold(5432);
        assert_eq!((t.take(5432), t.take(5432), t.take(80)), (5433, 5434, 8080));
    }
}
