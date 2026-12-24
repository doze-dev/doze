//! What one Compose service calls another. Under Compose a service's name is a host name; here a block reaches
//! another through a reference (`container.db.address`), which also has it woken first. So a value that names a
//! service where a host stands is written with one: `postgres://app:app@db:5432/app`, `cache:6379`, `DB_HOST: db`.

use super::interpolate::Place;
use crate::expr::Expr;
use std::collections::{BTreeMap, BTreeSet};

/// What another service of the file became.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    /// `container.db`.
    pub(super) reference: String,
    /// The port inside it; 0 for none.
    pub(super) port: u16,
    /// The port it has on this machine.
    pub(super) fronted: u16,
    pub(super) enabled: bool,
}

/// The file's services by the names Compose knows them by, and which already waits for which.
#[derive(Debug, Default)]
pub(super) struct Links {
    pub(super) targets: BTreeMap<String, Target>,
    /// The services that have no block here.
    pub(super) without: BTreeSet<String>,
    waits: BTreeMap<String, BTreeSet<String>>,
}

impl Links {
    /// Whether `from` waits for `to`, by any path.
    fn reaches(&self, from: &str, to: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut next = vec![from];
        while let Some(at) = next.pop() {
            if at == to {
                return true;
            }
            if seen.insert(at) {
                next.extend(self.waits.get(at).into_iter().flatten().map(String::as_str));
            }
        }
        false
    }

    /// `from` is to refer to `to`: what it refers to, or why it cannot.
    pub(super) fn join(&mut self, from: &str, to: &str) -> Result<Target, &'static str> {
        let target = self.targets.get(to).ok_or("which has no container here")?;
        if !target.enabled {
            return Err("which is not enabled");
        }
        let target = target.clone();
        if self.reaches(to, from) {
            return Err("which waits for this one");
        }
        self.waits
            .entry(from.to_owned())
            .or_default()
            .insert(to.to_owned());
        Ok(target)
    }
}

/// The host at the start of `s`.
fn host(s: &str) -> &str {
    let end = s.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
    s.get(..end.unwrap_or(s.len())).unwrap_or(s)
}

/// The number after `:` at the start of `s`, and what follows it.
fn port(s: &str) -> Option<(u16, &str)> {
    let digits = s.strip_prefix(':')?;
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let (n, rest) = digits.split_at_checked(end)?;
    Some((n.parse().ok()?, rest))
}

/// What a variable's name says its value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A host; its port may be in a variable that starts with as much of the name.
    Host(usize),
    Address,
}

/// A name's last word, as `DB_HOST`, `dbHost` and `PGHOST` have one, and `RABBITMQ_DEFAULT_VHOST` has not.
fn role(key: &str) -> Option<Role> {
    const RUN_ON: [&str; 9] = [
        "PG", "DB", "MYSQL", "REDIS", "MONGO", "SMTP", "MAIL", "AMQP", "KAFKA",
    ];
    let upper = key.to_ascii_uppercase();
    let word = |end: &str| {
        let before = upper.strip_suffix(end)?;
        let written = key.get(before.len()..)?;
        let parted = before.is_empty() || before.ends_with(['_', '-', '.']);
        let camel = written.starts_with(|c: char| c.is_ascii_uppercase())
            && key
                .get(..before.len())?
                .ends_with(|c: char| c.is_ascii_lowercase());
        (parted || camel || RUN_ON.contains(&before)).then_some(before.len())
    };
    let host = ["HOST", "HOSTNAME", "SERVER"].into_iter().find_map(word);
    let address = || ["ADDR", "ADDRESS"].into_iter().find_map(word);
    host.map(Role::Host)
        .or_else(|| address().map(|_| Role::Address))
}

/// One service's values being written, and what is said of the names that could not be.
pub(super) struct Writer<'l> {
    pub(super) links: &'l mut Links,
    /// The service whose values they are.
    pub(super) from: &'l str,
    pub(super) remarks: Vec<String>,
    /// The variables that took a host, with the service, by the start of their names (`DB_` of `DB_HOST`).
    hosts: BTreeMap<String, (String, String, Target)>,
}

impl<'l> Writer<'l> {
    pub(super) fn new(links: &'l mut Links, from: &'l str) -> Writer<'l> {
        Writer {
            links,
            from,
            remarks: Vec::new(),
            hosts: BTreeMap::new(),
        }
    }

    fn known(&self, name: &str) -> bool {
        name != self.from
            && (self.links.targets.contains_key(name) || self.links.without.contains(name))
    }

    fn join(&mut self, key: &str, name: &str) -> Option<Target> {
        match self.links.join(self.from, name) {
            Ok(t) if t.port > 0 => Some(t),
            Ok(_) => {
                self.say(key, name, "which has no port");
                None
            }
            Err(why) => {
                self.say(key, name, why);
                None
            }
        }
    }

    fn say(&mut self, key: &str, name: &str, why: &str) {
        let line = format!("{key} names the service {name}, {why}: it is left as it was written");
        if !self.remarks.contains(&line) {
            self.remarks.push(line);
        }
    }

    /// `text`, a run of plain text of the value of `key`, with the services it names written as references.
    pub(super) fn write(&mut self, key: &str, text: &str, place: Place) -> Expr {
        if place.first && place.last && self.known(text) {
            return self.whole(key, text);
        }
        let mut out = Expr::default();
        let mut done = 0;
        let mut at = 0;
        while let Some(rest) = text.get(at..).filter(|r| !r.is_empty()) {
            let before = text.get(..at).unwrap_or_default();
            let name = host(rest);
            let after = rest.get(name.len()..).unwrap_or_default();
            let in_url = before.ends_with("//") || before.ends_with('@');
            let stands = in_url || before.ends_with(',') || at == 0 && place.first;
            let step = name
                .len()
                .max(rest.chars().next().map_or(1, char::len_utf8));
            let numbered = port(after);
            let bare = in_url && (after.is_empty() && place.last || after.starts_with(['/', '?']));
            if stands
                && self.known(name)
                && (numbered.is_some() || bare)
                && let Some(t) = self.join(key, name)
            {
                match numbered {
                    Some((n, _)) if n != t.port => {
                        self.say(
                            key,
                            name,
                            &format!("whose port {n} is not the one that is reached"),
                        );
                    }
                    _ => {
                        out.push_text(text.get(done..at).unwrap_or_default());
                        out.push(Expr::code(format!("{}.address", t.reference)));
                        done = text.len() - numbered.map_or(after.len(), |(_, r)| r.len());
                        at = done;
                        continue;
                    }
                }
            }
            at += step;
        }
        out.push_text(text.get(done..).unwrap_or_default());
        out
    }

    /// A value that is a service's name and nothing else: a host when the variable says so.
    fn whole(&mut self, key: &str, name: &str) -> Expr {
        let upper = key.to_ascii_uppercase();
        let Some(role) = role(key) else {
            let named = [
                "DB", "DATABASE", "NAME", "USER", "USERNAME", "PASSWORD", "PASS", "PWD", "SCHEMA",
                "VHOST",
            ];
            if !named.iter().any(|end| upper.ends_with(end)) {
                self.say(
                    key,
                    name,
                    "which it may mean as a host (then write a reference to the block)",
                );
            }
            return Expr::from(name);
        };
        let Some(t) = self.join(key, name) else {
            return Expr::from(name);
        };
        let Role::Host(start) = role else {
            return Expr::code(format!("{}.address", t.reference));
        };
        let code = format!("{}.host", t.reference);
        let start = upper.get(..start).unwrap_or_default().to_owned();
        self.hosts
            .insert(start, (key.to_owned(), name.to_owned(), t));
        Expr::code(code)
    }

    /// The port that goes with a host written as a reference (`DB_PORT` beside `DB_HOST`). `values` are the variables
    /// as Compose would read them, `None` for one that nothing here sets. A port that would be the wrong one is said.
    pub(super) fn ports(
        &mut self,
        env: &mut [(String, Expr)],
        values: &BTreeMap<&str, Option<String>>,
    ) {
        for (start, (host, service, t)) in &self.hosts {
            let port = format!("{start}PORT");
            let beside = env.iter_mut().find(|(k, _)| k.to_ascii_uppercase() == port);
            let reference = format!("{}.port", t.reference);
            if let Some((key, value)) = beside {
                let said = values.get(key.as_str()).and_then(Option::as_deref);
                if said == Some(&t.port.to_string()) {
                    *value = Expr::code(reference);
                } else {
                    self.remarks.push(format!(
                        "{key} may not be the port of {service}, which is {} here: write {key} = {reference}",
                        t.fronted
                    ));
                }
            } else if t.fronted != t.port {
                self.remarks.push(format!(
                    "{host} is {service}, whose port is {} here and not {}: give the variable its port is read from the value {reference}",
                    t.fronted, t.port
                ));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn links() -> Links {
        let target = |r: &str, port, enabled| Target {
            reference: r.into(),
            port,
            fronted: port,
            enabled,
        };
        Links {
            targets: BTreeMap::from([
                ("api".to_owned(), target("container.api", 80, true)),
                ("db".to_owned(), target("container.db", 5432, true)),
                ("mq".to_owned(), target("module.events", 9092, true)),
                ("off".to_owned(), target("container.off", 1, false)),
            ]),
            without: BTreeSet::from(["built".to_owned()]),
            ..Links::default()
        }
    }

    fn written(key: &str, text: &str) -> (String, usize) {
        let mut l = links();
        let mut w = Writer::new(&mut l, "api");
        let all = Place {
            first: true,
            last: true,
        };
        let e = w.write(key, text, all);
        (e.hcl(), w.remarks.len())
    }

    #[test]
    fn a_service_where_a_host_stands_is_a_reference() {
        for (key, text, want) in [
            (
                "DSN",
                "postgres://a:b@db:5432/app",
                "\"postgres://a:b@${container.db.address}/app\"",
            ),
            (
                "DSN",
                "postgres://db/app",
                "\"postgres://${container.db.address}/app\"",
            ),
            (
                "BROKERS",
                "mq:9092,mq:9092",
                "\"${module.events.address},${module.events.address}\"",
            ),
            ("ADDR", "db:5432", "container.db.address"),
            ("DB_HOST", "db", "container.db.host"),
            ("DB_ADDR", "db", "container.db.address"),
            ("PGHOST", "db", "container.db.host"),
            ("dbHost", "db", "container.db.host"),
        ] {
            assert_eq!(written(key, text), (want.to_owned(), 0), "{text}");
        }
    }

    #[test]
    fn a_word_that_is_a_name_by_chance_is_left() {
        for (key, text) in [
            ("POSTGRES_DB", "db"),
            ("RABBITMQ_DEFAULT_VHOST", "db"),
            ("DIR", "/var/db"),
            ("DSN", "postgres://x:y@db2:5432/db"),
            ("DSN", "postgres://db:db@localhost/db"),
            ("SELF_HOST", "api"),
            ("X", "é db ü"),
        ] {
            assert_eq!(written(key, text), (crate::quote(text), 0), "{text}");
        }
    }

    #[test]
    fn a_host_s_port_goes_with_it() {
        for (value, fronted, want, remarks) in [
            (Some(Some("5432")), 5433, "container.db.port", 0),
            (Some(Some("6000")), 5432, "\"as it was\"", 1),
            (Some(None), 5432, "\"as it was\"", 1),
            (None, 5433, "\"as it was\"", 1),
            (None, 5432, "\"as it was\"", 0),
        ] {
            let mut l = links();
            l.targets.get_mut("db").unwrap().fronted = fronted;
            let mut w = Writer::new(&mut l, "api");
            let all = Place {
                first: true,
                last: true,
            };
            w.write("DB_HOST", "db", all);
            let key = if value.is_some() { "DB_PORT" } else { "OTHER" };
            let mut env = [(key.to_owned(), Expr::from("as it was"))];
            let values = BTreeMap::from([(key, value.flatten().map(str::to_owned))]);
            w.ports(&mut env, &values);
            assert_eq!(
                (env[0].1.hcl().as_str(), w.remarks.len()),
                (want, remarks),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_name_that_cannot_be_reached_is_said() {
        assert_eq!(written("X", "db:9999"), ("\"db:9999\"".into(), 1));
        assert_eq!(written("X_HOST", "off"), ("\"off\"".into(), 1));
        assert_eq!(
            written("X", "http://built:3000/"),
            ("\"http://built:3000/\"".into(), 1)
        );
    }

    #[test]
    fn no_two_wait_for_each_other() {
        let mut l = links();
        assert!(l.join("api", "db").is_ok());
        assert!(l.join("db", "mq").is_ok());
        assert_eq!(l.join("mq", "api"), Err("which waits for this one"));
        assert_eq!(l.join("db", "db"), Err("which waits for this one"));
    }
}
