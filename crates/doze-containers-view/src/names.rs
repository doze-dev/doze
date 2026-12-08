//! A container's `.doze` name as every surface says it: the name first, the port only when it is needed. A name
//! reaches the container without its port through doze's front door, which a doze program holds (the Doze app, or a
//! stack that is up); with none holding it (a CLI-only install with no stack up) the name needs a published port.

use crate::container;
use doze_containers_proto::control::ContainerView;

/// The name it is reached by: the first it holds (its own, then its label's), else the one the engine reported.
#[must_use]
pub fn name_of(c: &ContainerView) -> Option<&str> {
    c.names
        .iter()
        .find(|n| n.refused.is_none())
        .map(|n| n.host.as_str())
        .or(c.hostname.as_deref())
}

/// The address to open: `http://web.containers.doze` (https when its web port speaks only TLS) while a doze program
/// holds the front door (`fronted`), else the name with a published port (`http://web.containers.doze:8080`), else
/// `http://localhost:<port>` for a container with no name; `None` when it has nothing to open by.
#[must_use]
pub fn url(c: &ContainerView, fronted: bool) -> Option<String> {
    let published = container::ports(c)
        .iter()
        .find(|p| p.proto == "tcp")
        .and_then(|p| p.host);
    let https = c.names.first().is_some_and(|n| n.https);
    url_of(name_of(c), https, published, fronted)
}

/// [`url`] from its parts: the name, whether its web port speaks only TLS, a published host port.
#[must_use]
pub fn url_of(
    name: Option<&str>,
    https: bool,
    published: Option<u16>,
    fronted: bool,
) -> Option<String> {
    match (name, fronted, published) {
        (Some(host), true, _) => Some(format!("{}://{host}", if https { "https" } else { "http" })),
        (Some(host), false, Some(port)) => Some(format!("http://{host}:{port}")),
        (None, _, Some(port)) => Some(format!("http://localhost:{port}")),
        _ => None,
    }
}

/// [`url`], only for a container whose web port the engine found (its name says which): what a browser can open. A
/// database's published port is reached, not opened.
#[must_use]
pub fn web_url(c: &ContainerView, fronted: bool) -> Option<String> {
    c.names
        .iter()
        .any(|n| n.refused.is_none() && n.port.is_some())
        .then(|| url(c, fronted))
        .flatten()
}

/// Said beside a URL that carries its port because nothing holds the front door.
pub const NO_FRONT_DOOR: &str = "no doze program holds the front door here (the Doze app, or a stack that is up), so the name needs its port";

/// Said when there is nothing to open.
#[must_use]
pub fn nothing_to_open(name: &str, fronted: bool) -> String {
    if fronted {
        format!("{name} has no .doze name and publishes no port: nothing to open")
    } else {
        format!(
            "{name} publishes no port, and {NO_FRONT_DOOR}: open the Doze app or bring a stack up, or publish one with -p"
        )
    }
}

/// Said when an address was put on the clipboard.
#[must_use]
pub fn copied(url: &str) -> String {
    format!("copied {url}")
}

/// The names a label asked for that it does not have, each with why: `api.shop.doze: a label may name only …`.
#[must_use]
pub fn refused(c: &ContainerView) -> Vec<String> {
    c.names.iter().filter_map(|n| n.refused.clone()).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::container::tests::container;
    use doze_containers_proto::control::{ContainerPhase, NameView};
    use doze_runspec::{HostPort, PortMapping, Protocol};

    fn named(host: &str, https: bool) -> NameView {
        NameView {
            host: host.into(),
            port: Some(if https { 8443 } else { 80 }),
            https,
            refused: None,
        }
    }

    #[test]
    fn the_name_is_the_address_and_the_port_only_without_a_front_door() {
        let mut c = container("web", ContainerPhase::Running);
        c.names = vec![named("web.containers.doze", false)];
        assert_eq!(url(&c, true).unwrap(), "http://web.containers.doze");
        assert_eq!(url(&c, false), None, "nothing published, no front door");
        c.request.ports = vec![PortMapping {
            host_ip: None,
            host_port: HostPort::Fixed(8080),
            container_port: 80,
            protocol: Protocol::Tcp,
        }];
        assert_eq!(url(&c, false).unwrap(), "http://web.containers.doze:8080");
        c.names = vec![named("tls.containers.doze", true)];
        assert_eq!(url(&c, true).unwrap(), "https://tls.containers.doze");
        c.names.clear();
        assert_eq!(url(&c, true).unwrap(), "http://localhost:8080");
        assert!(nothing_to_open("web", false).contains("Doze app"));
    }

    #[test]
    fn only_a_found_web_port_is_opened_in_a_browser() {
        let mut c = container("db", ContainerPhase::Running);
        c.request.ports = vec![PortMapping {
            host_ip: None,
            host_port: HostPort::Fixed(5432),
            container_port: 5432,
            protocol: Protocol::Tcp,
        }];
        assert_eq!(web_url(&c, false), None, "no name: a port is not a page");
        c.names = vec![NameView {
            host: "db.containers.doze".into(),
            port: None,
            https: false,
            refused: None,
        }];
        assert_eq!(web_url(&c, true), None, "named, but no web port found");
        c.names = vec![named("web.containers.doze", false)];
        assert_eq!(web_url(&c, true).unwrap(), "http://web.containers.doze");
    }

    #[test]
    fn a_refused_name_is_never_the_address_and_says_why() {
        let mut c = container("web", ContainerPhase::Running);
        c.names = vec![
            NameView {
                host: "api.shop.doze".into(),
                port: None,
                https: false,
                refused: Some("api.shop.doze: a label may name only …".into()),
            },
            named("web.containers.doze", false),
        ];
        assert_eq!(name_of(&c), Some("web.containers.doze"));
        assert_eq!(refused(&c).len(), 1);
    }
}
