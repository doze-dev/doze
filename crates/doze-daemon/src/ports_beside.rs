//! A container's ports beside its main one (doze.hcl `port "web" { … }`), as doze listens for them and as the views say
//! them: each at the container's one address, at its own number. The one that is its page has its plain name, and is what
//! Open opens.

use crate::Labels;
use crate::entry::serves_http;
use crate::front::Front;
use crate::planners::Grant;
use crate::view::Open;
use doze_bind::LOOPBACK;
use doze_config::container_ports::Page;
use doze_config::model::ContainerPort;
use doze_config::{Instance, join_host_port, split_host_port};
use doze_control::PortView;
use doze_module_proto::msg::instance::Listener;
use doze_module_proto::network::MAIN;
use doze_order::Keyed;
use std::collections::BTreeMap;

/// What the plain name of `i` leads to: a port of its own. `None` for one with nothing a browser opens.
pub(crate) fn page(i: &Instance) -> Option<Page<'_>> {
    i.page(serves_http(i))
}

/// The listener of each port of `i` that is not its main one.
pub(crate) fn listeners(i: &Instance) -> Vec<Listener> {
    let page = page(i);
    let each = i.ports.iter();
    each.map(|p| {
        let http = p.speaks_http();
        let routed = http && page == Some(Page::Port(p));
        Listener {
            name: p.name.clone(),
            port: p.port,
            http,
            routes: if routed { vec!["@".into()] } else { Vec::new() },
            tcp: !http,
            transport: p.protocol,
            ..Default::default()
        }
    })
    .collect()
}

/// The ports of 127.0.0.1 that doze.hcl fixes for `i` beside its name, by listener: its own `port` and those with a
/// `host_port`.
pub(crate) fn fixed(i: &Instance) -> BTreeMap<String, u16> {
    let main = doze_config::ports::holds_own_port(i).then(|| (MAIN.to_owned(), i.port));
    let beside = i.ports.iter().filter(|p| p.host_port);
    main.into_iter()
        .chain(beside.map(|p| (p.name.clone(), p.port)))
        .keyed()
}

/// Sets what the ports of `i` say on `l`, each where `grant` has it, and what Open opens when its page is one of them.
pub(crate) fn say(l: &mut Labels, i: &Instance, grant: Option<&Grant>) {
    if i.ports.is_empty() {
        return;
    }
    let at = |p: &ContainerPort| match grant.and_then(|g| g.listeners.get(&p.name)) {
        Some(g) => g.addr.clone(),
        // Off by doze.hcl, or not to be had: no name leads to it.
        None => join_host_port(
            &std::net::IpAddr::from(LOOPBACK).to_string(),
            &p.port.to_string(),
        ),
    };
    l.ports = i.ports.iter().map(|p| view(i, p, at(p))).collect();
    let Some((page, main_http)) = page_of(i).filter(|_| i.enabled && grant.is_some()) else {
        return;
    };
    let routed = grant
        .and_then(|g| Some((g.listeners.get(&page.name)?, &g.host)))
        .is_some_and(|(p, host)| p.hosts.contains(host));
    let its = l.ports.iter().find(|p| p.name == page.name);
    l.open = open(&page, its.cloned().unwrap_or_default(), routed);
    not_the_page(l, main_http);
}

/// The main port's URL is its own to say, as Open opens another; one that speaks no http and writes no `url` has none.
fn not_the_page(l: &mut Labels, main_http: bool) {
    if !l.own_url {
        l.own_url = true;
        if !main_http {
            l.url.clear();
        }
    }
}

/// The port of `i` that is its page when that is not its main one, and whether the main one speaks http. A shared
/// container is read as the one who runs it does, with this project's URLs.
pub(crate) fn page_of(i: &Instance) -> Option<(ContainerPort, bool)> {
    let whole = whole(i);
    let main_http = serves_http(&whole);
    match whole.page(main_http)? {
        Page::Main => None,
        Page::Port(p) => Some((p.clone(), main_http)),
    }
}

/// `i` with the settings of the shared container it names, when it names one.
pub(crate) fn whole(i: &Instance) -> std::borrow::Cow<'_, Instance> {
    let settings = i.shared().map(|s| &s.settings);
    match settings.and_then(|s| s.instance(&i.name).ok()) {
        Some(own) => std::borrow::Cow::Owned(Instance {
            url: i.url.clone(),
            ports: i.ports.clone(),
            enabled: i.enabled,
            ..own
        }),
        None => std::borrow::Cow::Borrowed(i),
    }
}

/// Port `p` of `i` as a view says it, reached at `address`.
pub(crate) fn view(i: &Instance, p: &ContainerPort, address: String) -> PortView {
    if !i.enabled {
        return PortView {
            name: p.name.clone(),
            address,
            ..PortView::default()
        };
    }
    PortView {
        name: p.name.clone(),
        url: p.url_at(&address),
        url_shown: i.port_url_shown(p, &address).unwrap_or_default(),
        localhost: String::new(),
        unopened: 0,
        address,
    }
}

/// What Open opens for the page `p`, said as `its`: the container's plain name when that leads there (`routed`), else the
/// port. A URL with a secret in it is opened as it is said, so that one rule hides it wherever it is shown.
pub(crate) fn open(p: &ContainerPort, its: PortView, routed: bool) -> Open {
    match doze_config::console::at(&its.url, p.port) {
        Some(page) if routed && its.url_shown.is_empty() => Open::Page(page),
        _ => Open::At(its.url),
    }
}

/// What Open will open for `i` once its stack is up, when that is one of its `ports`; `named` is whether it will have a name.
pub(crate) fn declared_page(i: &Instance, ports: &[PortView], named: bool) -> Option<Open> {
    let (page, _) = page_of(i).filter(|_| i.enabled)?;
    let its = ports.iter().find(|p| p.name == page.name)?;
    Some(open(&page, its.clone(), named && !i.no_routes))
}

/// Where doze has `name`'s listeners, now that they are open: the number each got, and those on 127.0.0.1.
pub(crate) fn opened(l: &mut Labels, front: &Front, name: &str) {
    let mut local = front.localhosts(name);
    let at = front.ports(name);
    for p in &mut l.ports {
        p.localhost = local.remove(&p.name).unwrap_or_default();
        let Some((host, _)) = split_host_port(&p.address) else {
            continue;
        };
        if let Some(port) = at.get(&p.name) {
            let now = join_host_port(&host, &port.to_string());
            p.url = p.url.replace(&p.address, &now);
            p.url_shown = p.url_shown.replace(&p.address, &now);
            p.address = now;
        }
    }
    (l.name_only, l.localhost) = (
        front.name_only(name),
        local.remove(MAIN).unwrap_or_default(),
    );
}

#[cfg(test)]
#[path = "ports_beside_tests.rs"]
mod tests;
