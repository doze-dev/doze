use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::Error;

/// The transport of a published or exposed port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Protocol {
    /// `tcp`, the default.
    Tcp,
    /// `udp`
    Udp,
    /// `sctp`
    Sctp,
}

impl Protocol {
    /// The lowercase name, as it is written after the `/`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
            Self::Sctp => "sctp",
        }
    }
}

/// Which host port a container port is published on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostPort {
    /// Any free port (`-p 80`).
    Any,
    /// This port (`-p 8080:80`).
    Fixed(u16),
    /// The first free port of this range, both ends included (`-p 8000-8010:80`).
    Range(u16, u16),
}

/// One container port and where on the host it is published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortMapping {
    /// The host address to listen on; `None` is every address.
    pub host_ip: Option<IpAddr>,
    /// The host port.
    pub host_port: HostPort,
    /// The port in the container.
    pub container_port: u16,
    /// The transport.
    pub protocol: Protocol,
}

impl PortMapping {
    /// The container side as Docker keys it: `80/tcp`.
    #[must_use]
    pub fn container_key(&self) -> String {
        format!("{}/{}", self.container_port, self.protocol.as_str())
    }
}

/// Reads one `-p` value as Docker's `nat.ParsePortSpec` does and expands ranges into one mapping per container port:
/// `80`, `8080:80`, `127.0.0.1:8080:80/udp`, `127.0.0.1::80`, `[::1]:8080:80`, `8000-8002:9000-9002`,
/// `8000-8010:80`.
///
/// # Errors
/// A bad address, port, range or protocol, in Docker's wording.
pub fn parse_port_spec(raw: &str) -> Result<Vec<PortMapping>, Error> {
    let (ip, host, container) = split_parts(raw);
    let (proto, container) = split_proto(container);
    let host_ip = parse_ip(&ip)?;
    if container.is_empty() {
        return Err(Error::invalid(format!("no port specified: {raw}<empty>")));
    }
    let (start, end) = parse_port_range(container)
        .map_err(|_| Error::invalid(format!("invalid containerPort: {container}")))?;
    let host_range = if host.is_empty() {
        None
    } else {
        Some(
            parse_port_range(host)
                .map_err(|_| Error::invalid(format!("invalid hostPort: {host}")))?,
        )
    };
    if let Some((host_start, host_end)) = host_range
        && end - start != host_end - host_start
        && end != start
    {
        return Err(Error::invalid(format!(
            "invalid ranges specified for container and host Ports: {container} and {host}"
        )));
    }
    let protocol = parse_protocol(proto)?;
    Ok((start..=end)
        .map(|port| PortMapping {
            host_ip,
            host_port: host_port_for(host_range, port - start, start == end),
            container_port: port,
            protocol,
        })
        .collect())
}

fn host_port_for(range: Option<(u16, u16)>, offset: u16, single: bool) -> HostPort {
    match range {
        None => HostPort::Any,
        Some((start, end)) if single && start != end => HostPort::Range(start, end),
        Some((start, _)) => HostPort::Fixed(start.saturating_add(offset)),
    }
}

/// The last two colon-separated parts are the ports; whatever is before them is the address.
fn split_parts(raw: &str) -> (String, &str, &str) {
    let parts: Vec<&str> = raw.split(':').collect();
    match parts.as_slice() {
        [container] => (String::new(), "", container),
        [host, container] => (String::new(), host, container),
        [ip @ .., host, container] => (ip.join(":"), host, container),
        [] => (String::new(), "", ""),
    }
}

fn split_proto(raw: &str) -> (&str, &str) {
    match raw.split_once('/') {
        None | Some((_, "")) => ("tcp", raw.split('/').next().unwrap_or(raw)),
        Some((port, proto)) => (proto.split('/').next().unwrap_or(proto), port),
    }
}

fn parse_ip(text: &str) -> Result<Option<IpAddr>, Error> {
    if text.is_empty() {
        return Ok(None);
    }
    let bare = match text.strip_prefix('[') {
        Some(rest) => rest.strip_suffix(']').ok_or_else(|| {
            Error::invalid(format!("invalid IP address {text}: missing ']' in address"))
        })?,
        None => text,
    };
    bare.parse()
        .map(Some)
        .map_err(|_| Error::invalid(format!("invalid IP address: {bare}")))
}

fn parse_protocol(text: &str) -> Result<Protocol, Error> {
    match text.to_lowercase().as_str() {
        "tcp" => Ok(Protocol::Tcp),
        "udp" => Ok(Protocol::Udp),
        "sctp" => Ok(Protocol::Sctp),
        _ => Err(Error::invalid(format!("invalid proto: {text}"))),
    }
}

/// Reads `80` or `8000-8010` as a range with both ends included.
///
/// # Errors
/// Empty text, a port that is not a number up to 65535, or a range that runs backwards; in Docker's wording.
pub fn parse_port_range(text: &str) -> Result<(u16, u16), Error> {
    if text.is_empty() {
        return Err(Error::invalid("empty string specified for ports."));
    }
    let port = |p: &str| {
        let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        p.parse::<u16>()
            .ok()
            .filter(|_| digits)
            .ok_or_else(|| Error::invalid(format!("invalid port: {}", crate::signal::clip(p))))
    };
    let Some((start, end)) = text.split_once('-') else {
        let one = port(text)?;
        return Ok((one, one));
    };
    let (start, end) = (port(start)?, port(end)?);
    if end < start {
        return Err(Error::invalid(format!(
            "invalid range specified for port: {text}"
        )));
    }
    Ok((start, end))
}

/// Reads an exposed port (`80`, `80/udp`, `8000-8002/tcp`) into Docker's keys (`80/tcp`).
///
/// # Errors
/// A bad port, range or protocol, in Docker's wording.
pub fn parse_expose(text: &str) -> Result<Vec<String>, Error> {
    let (proto, port) = split_proto(text);
    let protocol = parse_protocol(proto)?;
    let (start, end) = parse_port_range(port).map_err(|e| {
        Error::invalid(format!(
            "invalid range format for --expose: {text}, error: {e}"
        ))
    })?;
    Ok((start..=end)
        .map(|p| format!("{p}/{}", protocol.as_str()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(spec: &str) -> PortMapping {
        let mut all = parse_port_spec(spec).unwrap();
        assert_eq!(all.len(), 1, "{spec}");
        all.remove(0)
    }

    #[test]
    fn the_forms_of_dash_p() {
        let m = one("80");
        assert_eq!(
            (m.host_ip, m.host_port, m.container_port, m.protocol),
            (None, HostPort::Any, 80, Protocol::Tcp)
        );
        assert_eq!(one("8080:80").host_port, HostPort::Fixed(8080));
        let m = one("127.0.0.1:8080:80/udp");
        assert_eq!(m.host_ip, Some("127.0.0.1".parse().unwrap()));
        assert_eq!(
            (m.host_port, m.protocol),
            (HostPort::Fixed(8080), Protocol::Udp)
        );
        assert_eq!(m.container_key(), "80/udp");
        let m = one("127.0.0.1::80");
        assert_eq!(m.host_port, HostPort::Any);
        let m = one("[::1]:8080:80/SCTP");
        assert_eq!(m.host_ip, Some("::1".parse().unwrap()));
        assert_eq!(m.protocol, Protocol::Sctp);
        assert_eq!(one("::1:8080:80").host_ip, Some("::1".parse().unwrap()));
        assert_eq!(one("8000-8010:80").host_port, HostPort::Range(8000, 8010));
        assert_eq!(one("80/").protocol, Protocol::Tcp);
    }

    #[test]
    fn ranges_expand_pairwise() {
        let all = parse_port_spec("8000-8002:9000-9002").unwrap();
        let pairs: Vec<_> = all
            .iter()
            .map(|m| (m.host_port, m.container_port))
            .collect();
        assert_eq!(
            pairs,
            [
                (HostPort::Fixed(8000), 9000),
                (HostPort::Fixed(8001), 9001),
                (HostPort::Fixed(8002), 9002)
            ]
        );
        assert_eq!(parse_port_spec("9000-9002").unwrap().len(), 3);
    }

    #[test]
    fn errors_are_dockers() {
        for (spec, want) in [
            ("", "no port specified: <empty>"),
            ("8080:", "no port specified: 8080:<empty>"),
            ("abc", "invalid containerPort: abc"),
            ("70000", "invalid containerPort: 70000"),
            ("x:80", "invalid hostPort: x"),
            ("90-80", "invalid containerPort: 90-80"),
            (
                "1-3:1-2",
                "invalid ranges specified for container and host Ports: 1-2 and 1-3",
            ),
            ("80/icmp", "invalid proto: icmp"),
            ("999.1.1.1:80:80", "invalid IP address: 999.1.1.1"),
        ] {
            assert_eq!(
                parse_port_spec(spec).unwrap_err().to_string(),
                want,
                "{spec}"
            );
        }
    }

    #[test]
    fn expose_gives_keys() {
        assert_eq!(parse_expose("80").unwrap(), ["80/tcp"]);
        assert_eq!(parse_expose("53/udp").unwrap(), ["53/udp"]);
        assert_eq!(parse_expose("1-3").unwrap().len(), 3);
        assert!(parse_expose("x").is_err());
    }
}
