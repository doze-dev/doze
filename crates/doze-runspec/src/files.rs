use std::fmt::Write as _;
use std::net::IpAddr;

use crate::Error;

/// The address word in `--add-host` that stands for the host's own address.
pub const HOST_GATEWAY: &str = "host-gateway";

/// What `/etc/hosts` of a container is made from.
#[derive(Debug, Clone, Copy)]
pub struct HostsInputs<'a> {
    /// The container's host name.
    pub hostname: &'a str,
    /// Its domain name; may be empty.
    pub domainname: &'a str,
    /// The container's own addresses, one line each. Empty for a container with no network of its own.
    pub addresses: &'a [IpAddr],
    /// `--add-host` values, `name:address` or `name=address`, in the order given.
    pub extra_hosts: &'a [String],
    /// What `host-gateway` stands for; one line per address.
    pub host_gateway: &'a [IpAddr],
    /// Whether to add `host.docker.internal` and `gateway.docker.internal` for the gateway, as Docker Desktop
    /// answers them, unless the request already names them.
    pub desktop_names: bool,
    /// Whether the container has IPv6, which decides if the `::1` and `ip6-` lines are written.
    pub ipv6: bool,
}

/// Reads one `--add-host` value as Docker's client does: `name:address` or `name=address`, the address optionally
/// in square brackets, or the word `host-gateway`. Returns the name and the address as written.
///
/// # Errors
/// No separator, an empty name, a name with a colon (`bad format for add-host`), or an address that is not one
/// (`invalid IP address in add-host`).
pub fn parse_extra_host(text: &str) -> Result<(String, String), Error> {
    let bad = || Error::invalid(format!("bad format for add-host: {text:?}"));
    let (name, address) = text
        .split_once('=')
        .or_else(|| text.split_once(':'))
        .ok_or_else(bad)?;
    if name.is_empty() || name.contains(':') {
        return Err(bad());
    }
    if address == HOST_GATEWAY {
        return Ok((name.to_owned(), address.to_owned()));
    }
    let bare = address
        .strip_prefix('[')
        .and_then(|a| a.strip_suffix(']'))
        .filter(|a| !a.is_empty())
        .unwrap_or(address);
    if bare.parse::<IpAddr>().is_err() {
        return Err(Error::invalid(format!(
            "invalid IP address in add-host: {bare:?}"
        )));
    }
    Ok((name.to_owned(), bare.to_owned()))
}

/// Writes `/etc/hosts` as Moby's libnetwork does: the localhost lines, the extra hosts in order, then the
/// container's own name at each of its addresses. Each line is `address<TAB>names`.
///
/// # Errors
/// A bad `--add-host` value, or `host-gateway` when no gateway address is known.
pub fn hosts_file(inputs: HostsInputs<'_>) -> Result<Vec<u8>, Error> {
    let mut out = String::from("127.0.0.1\tlocalhost\n");
    if inputs.ipv6 {
        out.push_str("::1\tlocalhost ip6-localhost ip6-loopback\n");
        out.push_str("fe00::\tip6-localnet\nff00::\tip6-mcastprefix\n");
        out.push_str("ff02::1\tip6-allnodes\nff02::2\tip6-allrouters\n");
    }
    let mut named = Vec::new();
    for extra in inputs.extra_hosts {
        let (name, address) = parse_extra_host(extra)?;
        if address == HOST_GATEWAY {
            if inputs.host_gateway.is_empty() {
                return Err(Error::invalid(
                    "unable to derive the IP value for host-gateway",
                ));
            }
            for gateway in inputs.host_gateway {
                let _ = writeln!(out, "{gateway}\t{name}");
            }
        } else {
            let _ = writeln!(out, "{address}\t{name}");
        }
        named.push(name);
    }
    if inputs.desktop_names {
        for name in ["host.docker.internal", "gateway.docker.internal"] {
            for gateway in inputs
                .host_gateway
                .iter()
                .filter(|_| !named.iter().any(|n| n == name))
            {
                let _ = writeln!(out, "{gateway}\t{name}");
            }
        }
    }
    let mut names = inputs.hostname.to_owned();
    if !inputs.domainname.is_empty() {
        names = format!("{names}.{}", inputs.domainname);
    }
    if let Some((short, _)) = names.split_once('.') {
        names = format!("{names} {short}");
    }
    for address in inputs
        .addresses
        .iter()
        .filter(|a| inputs.ipv6 || a.is_ipv4())
    {
        let _ = writeln!(out, "{address}\t{names}");
    }
    Ok(out.into_bytes())
}

/// Writes `/etc/hostname`: the host name and a newline.
#[must_use]
pub fn hostname_file(hostname: &str) -> Vec<u8> {
    format!("{hostname}\n").into_bytes()
}

/// The parts of a `resolv.conf` that matter.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvConf {
    /// `nameserver` lines, in order.
    pub nameservers: Vec<String>,
    /// The domains of the last `search` line.
    pub search: Vec<String>,
    /// The words of every `options` line.
    pub options: Vec<String>,
}

/// Reads a `resolv.conf` as Moby does: a line whose first word starts with `#` or `;` is a comment, the last
/// `search` (or `domain`) line wins, `options` lines add up, and anything else is passed over. Bytes that are not
/// UTF-8 are replaced, never refused.
#[must_use]
pub fn parse_resolv_conf(contents: &[u8]) -> ResolvConf {
    let mut conf = ResolvConf::default();
    for raw in contents.split(|b| *b == b'\n') {
        let line = String::from_utf8_lossy(raw);
        let mut words = line.split_whitespace().map(str::to_owned);
        match words.next().as_deref() {
            Some("nameserver") => conf.nameservers.extend(words.next()),
            Some("search" | "domain") => conf.search = words.collect(),
            Some("options") => conf.options.extend(words),
            _ => {}
        }
    }
    conf
}

fn address(server: &str) -> Option<IpAddr> {
    server.split('%').next().and_then(|a| a.parse().ok())
}

pub(crate) fn check_dns_servers(servers: &[String]) -> Result<(), Error> {
    match servers.iter().find(|server| address(server).is_none()) {
        Some(bad) => Err(Error::invalid(format!(
            "IP address is not correctly formatted: {bad}"
        ))),
        None => Ok(()),
    }
}

/// The DNS settings of a request, which replace the host's part by part.
#[derive(Debug, Clone, Copy, Default)]
pub struct DnsOverrides<'a> {
    /// `--dns`
    pub servers: &'a [String],
    /// `--dns-search`; a single `.` means "no search list".
    pub search: &'a [String],
    /// `--dns-opt`
    pub options: &'a [String],
}

/// Writes the container's `/etc/resolv.conf` from the CONTENTS of the host's and the request's overrides.
///
/// Without `--dns`, the host's name servers are used, less the loopback ones (and the IPv6 ones when the container
/// has no IPv6), which could not be reached from inside; if none is left, Google's public resolvers stand in, as in
/// Docker. Lines are written in the order name servers, search, options.
///
/// # Errors
/// A `--dns` value that is not an address, in Docker's wording.
pub fn resolv_conf_file(host: &[u8], dns: DnsOverrides<'_>, ipv6: bool) -> Result<Vec<u8>, Error> {
    let parsed = parse_resolv_conf(host);
    check_dns_servers(dns.servers)?;
    let mut servers: Vec<String> = if dns.servers.is_empty() {
        let usable =
            |s: &String| address(s).is_some_and(|a| !a.is_loopback() && (ipv6 || a.is_ipv4()));
        parsed.nameservers.into_iter().filter(usable).collect()
    } else {
        dns.servers.to_vec()
    };
    if servers.is_empty() {
        servers = vec!["8.8.8.8".to_owned(), "8.8.4.4".to_owned()];
        if ipv6 {
            servers.push("2001:4860:4860::8888".to_owned());
            servers.push("2001:4860:4860::8844".to_owned());
        }
    }
    let search = if dns.search.is_empty() {
        parsed.search
    } else {
        dns.search.to_vec()
    };
    let options = if dns.options.is_empty() {
        parsed.options
    } else {
        dns.options.to_vec()
    };
    let mut out = String::new();
    for server in servers {
        let _ = writeln!(out, "nameserver {server}");
    }
    if !search.is_empty() && search.join(" ").trim() != "." {
        let _ = writeln!(out, "search {}", search.join(" "));
    }
    if !options.is_empty() {
        let _ = writeln!(out, "options {}", options.join(" "));
    }
    Ok(out.into_bytes())
}
