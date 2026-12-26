//! `port "<name>" { port = … }` in a `container` block: each port it has beside its main one (its `port`). A management
//! page beside the port that takes messages, say. All of them are at the container's one name, each at its own number.
//!
//! They are declared with the block's name, before any block is decoded, as other blocks refer to them:
//! `container.<block>.ports.<name>.url`.

use crate::attrs::join_host_port;
use crate::body::{Block, Body};
use crate::container::words as w;
use crate::error::{Result as LoadResult, diag_error, pos_err};
use crate::load::{Loader, Runnable};
use crate::model::{Config, ContainerDecl, ContainerPort, Instance, Kind, Transport, title};
use doze_hcl::Value;
use doze_hcl::decode::Schema;
use doze_hcl::value::quote::go_quote;
use doze_order::Keyed;
use std::collections::BTreeMap;

/// The port named so is the container's page, when it speaks http.
pub const PAGE: &str = "web";

/// What a block's plain name leads to, and Open opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page<'a> {
    /// Its main port.
    Main,
    Port(&'a ContainerPort),
}

/// The two numbers of a port, the main one's first of all: every other is compared with them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Main {
    pub(crate) inside: u16,
    /// Where clients reach it.
    pub(crate) port: u16,
}

/// What is wrong with a port, and what to do about it.
pub(crate) type Wrong = (String, &'static str);

impl ContainerPort {
    /// Whether a browser may open it: its `url` says so, and one that writes none does unless it carries UDP.
    #[must_use]
    pub fn speaks_http(&self) -> bool {
        !self.protocol.udp() && (self.url.is_empty() || crate::url::is_web(&self.url))
    }

    /// How a client reaches it at `address`: its own `url` there, else http; empty for a port that speaks neither.
    #[must_use]
    pub fn url_at(&self, address: &str) -> String {
        if !self.url.is_empty() {
            crate::url::at(&self.url, address)
        } else if self.protocol.udp() || address.is_empty() {
            String::new()
        } else {
            format!("http://{address}")
        }
    }

    /// The port as doze.hcl writes it: `port "web"`.
    #[must_use]
    pub fn title(&self) -> String {
        format!("{} {}", w::PORT, go_quote(&self.name))
    }

    /// Its numbers, as another port is compared with them.
    fn numbers(&self) -> Main {
        Main {
            inside: self.inside,
            port: self.port,
        }
    }
}

impl Instance {
    /// The port of `ports` that is called `name`.
    #[must_use]
    pub fn port_named(&self, name: &str) -> Option<&ContainerPort> {
        self.ports.iter().find(|p| p.name == name)
    }

    /// What its plain name leads to; `main_http` is whether its main port speaks http. `http://<name>` is port 80, so
    /// whichever port has that number comes first.
    #[must_use]
    pub fn page(&self, main_http: bool) -> Option<Page<'_>> {
        let main = main_http.then_some(Page::Main);
        if matches!(self.port, 80 | 443) && main_http {
            return main;
        }
        let web = || self.ports.iter().filter(|p| p.speaks_http());
        let first = web()
            .find(|p| p.port == 80)
            .or_else(|| web().find(|p| p.name == PAGE));
        first
            .map(Page::Port)
            .or(main)
            .or_else(|| web().next().map(Page::Port))
    }
}

/// Why `p` cannot be beside `main` and the ports `before` it; `named` is whether the container is to have a name.
pub(crate) fn wrong(
    p: &ContainerPort,
    main: Main,
    before: &[ContainerPort],
    named: bool,
) -> Option<Wrong> {
    let what = p.title();
    if !crate::shared_settings::valid_name(&p.name) || p.name == doze_module_proto::network::MAIN {
        return Some((
            format!("{what}: a port's name is a–z, 0–9 and -, and not \"main\""),
            "name it for what it serves, as in port \"web\"",
        ));
    }
    if before.iter().any(|o| o.name == p.name) {
        return Some((
            format!("{what} is declared twice"),
            "give one of the two another name",
        ));
    }
    let others = before.iter().map(|o| (o.title(), o.numbers()));
    for (other, o) in std::iter::once(("the container's own `port`".to_owned(), main)).chain(others)
    {
        if o.inside == p.inside {
            return Some((
                format!("{what} is {}, and so is {other}", p.inside),
                "write a port once; for TCP and UDP at one number, write protocol = \"both\"",
            ));
        }
        if o.port == p.port {
            return Some((
                format!("{what} is reached at {}, and so is {other}", p.port),
                "give one of the two another host_port",
            ));
        }
    }
    let taken = matches!(main.port, 80 | 443);
    (named && (p.port == 443 || p.port == 80 && (taken || !p.speaks_http()))).then(|| {
        (
            format!(
                "{what} cannot be at {} here: at the container's name, doze itself answers http and https",
                p.port
            ),
            "take the block out if doze's own https is enough, or give the port another host_port",
        )
    })
}

/// `ports` of a shared container, each checked after those before it. The daemon that runs it has names, whatever the
/// project that asks has.
pub(crate) fn check(main: Main, ports: &[ContainerPort]) -> Result<(), String> {
    for (n, p) in ports.iter().enumerate() {
        if p.inside == 0 || p.port == 0 {
            return Err(format!("{} is no port", p.title()));
        }
        if !p.host_port && p.port != p.inside {
            return Err(format!(
                "{} is reached at another number than its own, and has no host_port",
                p.title()
            ));
        }
        let before = ports.get(..n).unwrap_or_default();
        if let Some((why, _)) = wrong(p, main, before, true) {
            return Err(why);
        }
    }
    match ports.is_empty() || main.inside > 0 {
        true => Ok(()),
        false => Err("a named port needs a port beside it".into()),
    }
}

fn schema() -> Schema {
    Schema::default()
        .attr(w::PORT, true)
        .attr(w::HOST_PORT, false)
        .attr(crate::protocol::WORD, false)
        .attr(crate::url::WORD, false)
}

impl<'a> Loader<'a, '_> {
    /// The `port` blocks in `body`, that of the container `name`, whose main port is `main`.
    pub(crate) fn container_ports(
        &mut self,
        body: &Body<'a>,
        run: &Runnable<'a>,
        (name, main): (&str, Main),
        named: bool,
    ) -> LoadResult<Vec<ContainerPort>> {
        let (inner, _, ds) = body.partial_content(&Schema::default().block(w::PORT, &["name"]));
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        let what = title(Kind::Container, "", name);
        let mut all: Vec<ContainerPort> = Vec::new();
        for b in &inner.blocks {
            let p = self.container_port(b, run, name)?;
            if main.inside == 0 {
                return Err(pos_err(
                    self.files,
                    &b.def,
                    format!("{what}: {} is beside a `port` it does not have", p.title()),
                    format!("write the port as port = {}", p.inside),
                ));
            }
            if let Some((why, fix)) = wrong(&p, main, &all, named) {
                return Err(pos_err(self.files, &b.def, format!("{what}: {why}"), fix));
            }
            all.push(p);
        }
        Ok(all)
    }

    fn container_port(
        &mut self,
        b: &Block<'a>,
        run: &Runnable<'a>,
        name: &str,
    ) -> LoadResult<ContainerPort> {
        let (_, ds) = b.body.content(&schema());
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        let inside = self.port_attr(&b.body, run, name, w::PORT)?;
        let host = self.port_attr(&b.body, run, name, w::HOST_PORT)?;
        let port = if host > 0 { host } else { inside };
        Ok(ContainerPort {
            name: b.label(0).to_owned(),
            port,
            inside,
            host_port: host > 0,
            protocol: self.protocol_attr(&b.body, run, name)?,
            url: self.url_attr(&b.body, run, name, port)?,
        })
    }
}

/// `container.<name>.ports`: an object for each, with the words that the block has for its main port. `host` is where the
/// container is reached.
pub(crate) fn published(c: &ContainerDecl, host: &str) -> Value {
    let s = Value::string;
    let each = c.ports.iter().map(|p| {
        let address = match c.shared {
            Some(_) => c.port_addresses.get(&p.name).cloned().unwrap_or_default(),
            None => join_host_port(host, &p.port.to_string()),
        };
        let (host, port) = crate::url::reached_at(&address)
            .map_or((String::new(), 0), |(h, port)| {
                (h, port.parse().unwrap_or(p.port))
            });
        let attrs = BTreeMap::from([
            ("name".to_owned(), s(&p.name)),
            ("address".to_owned(), s(&address)),
            ("host".to_owned(), s(&host)),
            ("port".to_owned(), Value::int(i64::from(port))),
            (crate::url::WORD.to_owned(), s(&p.url_at(&address))),
        ]);
        (p.name.clone(), Value::Object(attrs))
    });
    Value::Object(each.keyed())
}

/// The `port` blocks of `cfg`'s container `name`, as they were declared.
pub(crate) fn declared(cfg: &Config, name: &str) -> Vec<ContainerPort> {
    cfg.declared_container(name)
        .map(|c| c.ports.clone())
        .unwrap_or_default()
}

/// What a port carries when nothing says otherwise.
pub(crate) fn tcp(t: &Transport) -> bool {
    *t == Transport::Tcp
}

#[cfg(test)]
#[path = "container_ports_tests.rs"]
mod tests;
