//! The pure half: from the stack's declarations to where everything will be.

use doze_module_proto::msg::instance::{Listener, Transport};
use doze_module_proto::network::{self, MAIN};
use doze_names::Name;
use std::collections::BTreeMap;

/// The listener for a [`Page`].
pub const PAGE: &str = "console";

/// A web page an instance's program serves by itself beside its main listener, on a loopback port it was told to take
/// (doze.hcl `console`): the instance's plain name leads there. doze listens for it where nobody has to know, so that
/// a connection by name wakes the instance, and never takes the program's own port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Where the program serves it (`127.0.0.1:8025`).
    pub at: String,
    pub port: u16,
    /// It speaks TLS there.
    pub tls: bool,
}

/// One instance as the configuration has it.
#[derive(Debug, Clone)]
pub struct Decl {
    /// The instance's name in the stack (`db`, `events`).
    pub name: String,
    /// The person's `port = …`; `None` takes the main listener's conventional port.
    pub port: Option<u16>,
    /// `routes = false` turns every route off for this instance (principle 7: the person can always say no).
    pub routes: bool,
    /// What the module declared (protocol 2's `network`); empty means one TCP listener, `main`.
    pub listeners: Vec<Listener>,
    /// The main listener's conventional port, from the module, when its `main` says 0.
    pub default_port: u16,
    /// Its web page beside its listeners, which then has its plain name (`@`); without names, or routes, there is nothing
    /// to lead to it.
    pub page: Option<Page>,
    /// doze.hcl gives every listener its port, not the main one alone: none of them moves when something else has it.
    pub written: bool,
}

/// A host a route gives, and whether it is the instance's own name or a twin claimed beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteHost {
    pub host: String,
    /// A child (`registry.events.shop.doze`) or sibling (`sync-aws.shop.doze`): claimed as a twin at the same address.
    pub twin: bool,
}

/// One listener, placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenerPlan {
    pub name: String,
    /// The port clients use, on the instance's address.
    pub port: u16,
    pub http: bool,
    /// The backend must be a loopback port, not a socket (D13).
    pub tcp_backend: bool,
    /// TCP, UDP or both on `port` (module protocol minor 5; doze.hcl `protocol`).
    pub transport: Transport,
    /// Hosts the front door sends to this listener; none when names are off or no route was asked for.
    pub routes: Vec<RouteHost>,
    /// It is for this page of the program's: what is listened on is a port of doze's choosing.
    pub page: Option<Page>,
    /// A person put it there ([`Decl::written`]).
    pub written: bool,
}

/// One instance, placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstancePlan {
    pub name: String,
    /// `<instance>.<stack>.doze`; `None` when names are off.
    pub host: Option<String>,
    pub listeners: Vec<ListenerPlan>,
}

impl ListenerPlan {
    /// Whether it may listen on another port than its own when something else has that one: a web page beside the main
    /// listener, whose port a module fixes and nobody can set, and which is found by its name (when the front door
    /// routes to it) or by the address doze shows. The main listener stays where the person put it.
    pub(crate) fn moves(&self, named: bool) -> bool {
        let found = !named || !self.routes.is_empty();
        self.name != MAIN && !self.written && self.http && self.transport == Transport::Tcp && found
    }
}

impl InstancePlan {
    /// The URL a person or a client uses for a listener, as the grant will say it, before anything is bound: fronted
    /// HTTP is port-less, other HTTP carries its port, TCP has none (its address is [`InstancePlan::addr`]).
    pub fn url(&self, l: &ListenerPlan) -> String {
        if !l.http {
            return String::new();
        }
        if let Some(r) = l.routes.first() {
            return format!("http://{}", r.host);
        }
        let host = self
            .host
            .clone()
            .unwrap_or_else(|| crate::LOOPBACK.to_string());
        format!("http://{host}:{}", l.port)
    }

    /// What the module is told of a listener, before anything is bound: its address, URL and routed hosts, and
    /// `backend`, where its engine listens.
    pub fn granted(
        &self,
        l: &ListenerPlan,
        backend: doze_module_proto::msg::instance::Address,
    ) -> doze_module_proto::msg::instance::Granted {
        doze_module_proto::msg::instance::Granted {
            addr: self.addr(l),
            url: self.url(l),
            hosts: l.routes.iter().map(|r| r.host.clone()).collect(),
            backend,
        }
    }

    /// `host:port` for a listener: what a client connects to.
    pub fn addr(&self, l: &ListenerPlan) -> String {
        let host = self
            .host
            .clone()
            .unwrap_or_else(|| crate::LOOPBACK.to_string());
        format!("{host}:{}", l.port)
    }
}

/// Where a stack's instances are put.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addressing {
    /// Names off: every listener on 127.0.0.1, told apart by port.
    Off,
    /// Names on, but this machine cannot give a name an address of its own (it is not set up, or on a Mac the
    /// network daemon serves another zone): each instance is still `<name>.<stack>.doze`, resolving to 127.0.0.1, and
    /// its ports must differ from every other's.
    Shared,
    /// Names on and the machine set up: each instance on an address of its own, so many hold one canonical port.
    Own,
}

impl Addressing {
    /// Whether instances are named.
    pub fn named(self) -> bool {
        self != Addressing::Off
    }
}

/// The whole stack, placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub stack: String,
    pub addressing: Addressing,
    pub instances: Vec<InstancePlan>,
}

impl Plan {
    /// The same stack with only `name` in it: what binding one instance (added at run time) takes.
    pub fn only(&self, name: &str) -> Plan {
        Plan {
            stack: self.stack.clone(),
            addressing: self.addressing,
            instances: self
                .instances
                .iter()
                .filter(|i| i.name == name)
                .cloned()
                .collect(),
        }
    }
}

/// Places every instance of `stack`. `addressing` is whether names are on and whether the machine can give
/// addresses (the caller asks [`doze_names::pool_usable`]). Every problem is returned at once, each naming what is
/// involved.
pub fn plan(stack: &str, decls: &[Decl], addressing: Addressing) -> Result<Plan, Vec<String>> {
    let mut errs = Vec::new();
    let mut instances = Vec::new();
    for d in decls {
        match place(stack, d, addressing.named()) {
            Ok(p) => instances.push(p),
            Err(e) => errs.extend(e.into_iter().map(|e| format!("{}: {e}", d.name))),
        }
    }
    errs.extend(collisions(&instances, addressing));
    if errs.is_empty() {
        let stack = stack.to_string();
        Ok(Plan {
            stack,
            addressing,
            instances,
        })
    } else {
        Err(errs)
    }
}

fn main_only() -> Vec<Listener> {
    let main = Listener {
        name: MAIN.to_string(),
        port: 0,
        http: false,
        routes: Vec::new(),
        tcp: false,
        ..Default::default()
    };
    vec![main]
}

fn place(stack: &str, d: &Decl, names: bool) -> Result<InstancePlan, Vec<String>> {
    let listeners = if d.listeners.is_empty() {
        main_only()
    } else {
        d.listeners.clone()
    };
    let errs = network::validate(&listeners);
    if !errs.is_empty() {
        return Err(errs);
    }
    let host = names.then(|| Name::qualified(&d.name, stack).host);
    let page = page_plan(d, host.as_deref());
    let mut out = Vec::new();
    for l in &listeners {
        let port = match (l.name == MAIN, d.port) {
            (true, Some(p)) => p,
            (true, None) if l.port == 0 => d.default_port,
            _ => l.port,
        };
        if port == 0 {
            return Err(vec![
                "the main listener has no port: set `port = …`".to_string(),
            ]);
        }
        let mut routes = match (&host, d.routes) {
            (Some(h), true) => route_hosts(l, h)?,
            _ => Vec::new(),
        };
        if page.is_some() {
            routes.retain(|r| r.twin);
        }
        let name = l.name.clone();
        out.push(ListenerPlan {
            name,
            port,
            http: l.http,
            tcp_backend: l.tcp,
            transport: l.transport,
            routes,
            page: None,
            written: d.written,
        });
    }
    // The person's port can land on another listener's conventional one (of the same protocol: one port number may
    // carry TCP for one listener and UDP for another).
    let mut seen: BTreeMap<u16, Vec<(&str, Transport)>> = BTreeMap::new();
    for l in &out {
        let on = seen.entry(l.port).or_default();
        if let Some((other, _)) = on.iter().find(|(_, t)| t.overlaps(l.transport)) {
            let (a, b, p) = (other, l.name.as_str(), l.port);
            return Err(vec![format!("listeners {a:?} and {b:?} both use port {p}")]);
        }
        on.push((l.name.as_str(), l.transport));
    }
    out.extend(page);
    let name = d.name.clone();
    Ok(InstancePlan {
        name,
        host,
        listeners: out,
    })
}

/// The listener for `d`'s page, when the instance has a name (`host`) to lead there.
fn page_plan(d: &Decl, host: Option<&str>) -> Option<ListenerPlan> {
    let page = d.page.clone().filter(|_| d.routes)?;
    Some(ListenerPlan {
        name: PAGE.to_owned(),
        port: page.port,
        http: true,
        tcp_backend: true,
        transport: Transport::Tcp,
        routes: vec![RouteHost {
            host: host?.to_owned(),
            twin: false,
        }],
        page: Some(page),
        written: false,
    })
}

fn route_hosts(l: &Listener, host: &str) -> Result<Vec<RouteHost>, Vec<String>> {
    l.routes
        .iter()
        .map(|r| {
            let h = network::route_host(r, host).map_err(|e| vec![e])?;
            Ok(RouteHost {
                twin: h != host,
                host: h,
            })
        })
        .collect()
}

/// What two instances of one stack can both want: a host (a sibling route `sync-@` of `cloud` is `sync-cloud`'s own
/// name), or, without addresses of their own, a port on 127.0.0.1. Of two that may move, the second does.
fn collisions(instances: &[InstancePlan], addressing: Addressing) -> Vec<String> {
    let mut errs = Vec::new();
    let mut hosts: BTreeMap<String, String> = BTreeMap::new();
    for i in instances {
        if let Some(h) = &i.host {
            hosts.insert(h.clone(), format!("{:?}", i.name));
        }
    }
    let mut ports: BTreeMap<u16, Vec<(String, &ListenerPlan)>> = BTreeMap::new();
    for i in instances {
        for l in &i.listeners {
            for r in l.routes.iter().filter(|r| r.twin) {
                let what = format!("{:?}'s route to {}", i.name, r.host);
                if let Some(other) = hosts.insert(r.host.clone(), what.clone()) {
                    errs.push(format!(
                        "{other} and {what} are the same name: rename one of them"
                    ));
                }
            }
            // A page's port is the program's own: doze does not take it.
            if addressing != Addressing::Own && l.page.is_none() {
                let what = describe(i, l);
                let may_move = |l: &ListenerPlan| l.moves(addressing.named());
                let on = ports.entry(l.port).or_default();
                let clash = on
                    .iter()
                    .find(|(_, o)| {
                        o.transport.overlaps(l.transport) && !(may_move(o) && may_move(l))
                    })
                    .map(|(o, _)| o.clone());
                on.push((what.clone(), l));
                if let Some(other) = clash {
                    errs.push(format!(
                        "{other} and {what} both use port {}, but services are not on addresses of their own here \
                         (names are off, or the machine is not set up: `doze dns-setup`); give them distinct ports",
                        l.port
                    ));
                }
            }
        }
    }
    errs
}

fn describe(i: &InstancePlan, l: &ListenerPlan) -> String {
    if l.name == MAIN {
        format!("{:?}", i.name)
    } else {
        format!("{:?} (its {} listener)", i.name, l.name)
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
pub(crate) mod tests;
