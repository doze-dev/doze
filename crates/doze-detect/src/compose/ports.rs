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
        let port = crate::free::free_port(from, |p| self.0.contains(&p));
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
    /// The service gives a known image's program another port than its usual one.
    pub(super) moved: bool,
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

impl Port {
    /// The port a program on this machine reaches it at.
    pub(super) fn fronted(&self) -> u16 {
        if self.host > 0 {
            self.host
        } else {
            self.inside
        }
    }
}

/// How an entry reads in a remark.
fn shown(node: &Node) -> String {
    let field = |k: &str| node.get(k).and_then(Node::text).unwrap_or("?").to_owned();
    node.text().map_or_else(
        || format!("{}:{}", field("published"), field("target")),
        str::to_owned,
    )
}

/// The port the service's own command or variables give the program of `recipe`, when they do.
fn told(service: &Node, recipe: &Recipe, dotenv: &BTreeMap<String, String>) -> Option<u16> {
    let known = |t: &str| Value::read(t).resolve(dotenv);
    // `5433`, `:9005`, `0.0.0.0:7701`
    let number = |t: &str| t.rsplit(':').next()?.parse().ok().filter(|p| *p > 0);
    for (key, value) in super::service::variables(service) {
        if recipe.port_words.contains(&key) {
            return known(&value).as_deref().and_then(number);
        }
    }
    let lines =
        ["entrypoint", "command"].map(|k| service.get(k).map(Node::items).unwrap_or_default());
    let words: Vec<String> = lines
        .iter()
        .flatten()
        .filter_map(|n| known(n.text()?))
        .collect();
    let line = words.join(" ");
    let split = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';');
    let mut words = line.split(split).filter(|w| !w.is_empty());
    while let Some(word) = words.next() {
        for flag in recipe.port_words {
            let short = flag.len() == 2;
            let value = match word.strip_prefix(flag) {
                Some("") => words.clone().next(),
                Some(rest) => rest.strip_prefix('=').or(short.then_some(rest)),
                None => None,
            };
            if let Some(port) = value.and_then(number) {
                return Some(port);
            }
        }
    }
    None
}

/// Says what became of the published ports that are not `main`.
fn say_others(port: &mut Port, found: &[Entry], main: &Entry, known: bool) {
    let others: Vec<String> = found
        .iter()
        .filter(|e| *e != main)
        .map(|e| format!("{}{}", e.inside, if e.udp { "/udp" } else { "" }))
        .collect();
    let first = others.first().filter(|_| known && !found.contains(main));
    if let Some(first) = first {
        port.remarks.push(format!(
            "the file publishes {}, which is not reached from outside: a container has one port here, and it is {}, which programs use; for the other, write port = {first} and take out url and ready",
            others.join(" and "),
            main.inside
        ));
        return;
    }
    for other in others {
        port.remarks.push(format!(
            "port {other} is not reached from outside: a container has one port here, and it is {}",
            main.inside
        ));
    }
}

/// The port of `service`: for a known image the one its program listens on (the recipe's, or the one the command
/// gives it), whatever is published; else the first TCP one published, else the first.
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
    let told = recipe.and_then(|r| told(service, r, dotenv));
    port.moved = told
        .filter(|p| recipe.is_some_and(|r| r.port != *p))
        .is_some();
    let usual = told.or(recipe.map(|r| r.port)).unwrap_or(0);
    let main = if usual > 0 {
        let published = found.iter().find(|e| e.inside == usual && !e.udp);
        Some(published.cloned().unwrap_or(Entry {
            inside: usual,
            host: 0,
            udp: false,
        }))
    } else {
        if found.is_empty() {
            let exposed = list("expose").into_iter().filter_map(|n| entry(n, dotenv));
            found.extend(exposed.take(1));
        }
        let tcp = found.iter().find(|e| !e.udp);
        tcp.or(found.first()).cloned()
    };
    let Some(main) = main else {
        return port;
    };
    say_others(&mut port, &found, &main, usual > 0);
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
            // Only a side port is published: the program's own is still the one that is fronted.
            ("ports: ['8025:8025']", Some("mailpit"), (1025, 0, false, 1)),
            (
                "ports: ['15672:15672']",
                Some("rabbitmq"),
                (5672, 0, false, 1),
            ),
            (
                "ports: ['9000:9000']",
                Some("clickhouse"),
                (8123, 0, false, 1),
            ),
            ("image: x", None, (0, 0, false, 0)),
        ] {
            assert_eq!(read(text, recipe), want, "{text}");
        }
    }

    #[test]
    fn a_command_moves_a_known_image_s_port() {
        for (service, recipe, want) in [
            ("{command: postgres -p 5433}", "postgres", 5433),
            ("{command: [postgres, -c, port=5433]}", "postgres", 5433),
            (
                "{command: [postgres, -p5433], ports: ['1:5432']}",
                "postgres",
                5433,
            ),
            ("{environment: [PGPORT=5433]}", "postgres", 5433),
            (
                "{command: \"sh -c 'redis-server --port ${P:-6380}'\"}",
                "redis",
                6380,
            ),
            (
                "{command: redis-server --port 0 --tls-port 7000}",
                "redis",
                6379,
            ),
            (
                "{command: redis-server --port-x 7, ports: ['7:7']}",
                "redis",
                6379,
            ),
            (
                "{environment: {MP_SMTP_BIND_ADDR: '0.0.0.0:2525'}}",
                "mailpit",
                2525,
            ),
        ] {
            assert_eq!(read(service, Some(recipe)).0, want, "{service}");
        }
    }

    #[test]
    fn two_blocks_never_have_one_port() {
        let mut t = Taken::default();
        t.hold(5432);
        assert_eq!((t.take(5432), t.take(5432), t.take(80)), (5433, 5434, 8080));
    }
}
