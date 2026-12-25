use doze_order::Order;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use super::model::Endpoint;
use super::state::NetState;

/// The address of Docker's embedded DNS server inside every container on a user-defined network.
pub const EMBEDDED_DNS: &str = "127.0.0.11";
/// Seconds a client may keep an answer about a container, as Docker's server says.
pub const TTL: u32 = 600;

/// One name on one network and the addresses it stands for (several, when containers share an alias).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameRecord {
    /// The name, in lower case, without the network suffix.
    pub name: String,
    /// The addresses, IPv4 and IPv6 mixed, in the order the containers joined.
    pub addresses: Vec<IpAddr>,
}

/// What one of a container's networks knows: the names on it and the reverse name of each address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    /// The network's name, which is also the suffix every name on it can be asked with (`web.mynet`).
    pub network: String,
    /// The names.
    pub records: Vec<NameRecord>,
    /// Each address on the network and the name a reverse lookup gives: `<container name>.<network>`.
    pub reverse: Vec<(IpAddr, String)>,
}

/// Everything the DNS server answers for ONE container. Another container, even on the same network, has its own
/// view (its links are its own, and it may be on other networks).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DnsView {
    /// The container's user-defined networks, in the order they are searched: the first that knows a name answers
    /// and the others are not asked. The default bridge is never here: names do not resolve on it.
    pub zones: Vec<Zone>,
    /// Where questions go that no zone answers: `--dns` servers if given, otherwise the engine host's own
    /// resolvers, loopback ones included (the server asks them from the host's side, where they can be reached).
    pub upstream: Vec<IpAddr>,
    /// Whether such questions are passed on at all. Not from a container whose networks are all internal: it
    /// gets a server failure instead.
    pub forward: bool,
}

/// One DNS question, reduced to what the resolver decides on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// The IPv4 addresses of a name.
    A(String),
    /// The IPv6 addresses of a name.
    Aaaa(String),
    /// The name of an address.
    Ptr(IpAddr),
    /// Anything else (MX, TXT, another class): never answered from the view.
    Other(String),
}

/// What to do with a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Answer with these addresses (all of one family).
    Addresses(Vec<IpAddr>),
    /// Answer a reverse lookup with these names.
    Names(Vec<String>),
    /// Answer "no error, no records": the name is a container's, but it has no address of the family asked for.
    NoData,
    /// Answer "no such name".
    NxDomain,
    /// Answer "server failure": the name is not known here and this container's questions are not passed on.
    ServFail,
    /// Pass the question to [`DnsView::upstream`] and relay what comes back.
    Forward,
}

fn short_id(container: &str) -> String {
    container.chars().take(12).collect()
}

/// The names one attachment answers to on its network: the container's name, its short id, its host name if one
/// was given, and its aliases.
fn names_of(endpoint: &Endpoint) -> Vec<String> {
    let mut names = vec![
        endpoint.container_name.clone(),
        short_id(&endpoint.container),
    ];
    if !endpoint.hostname.is_empty() {
        names.push(endpoint.hostname.clone());
    }
    names.extend(endpoint.aliases.iter().cloned());
    names.iter().map(|name| name.to_ascii_lowercase()).collect()
}

fn add(records: &mut Vec<NameRecord>, name: String, addresses: impl Iterator<Item = IpAddr>) {
    let slot = match records.iter().position(|r| r.name == name) {
        Some(at) => at,
        None => {
            records.push(NameRecord {
                name,
                addresses: Vec::new(),
            });
            records.len() - 1
        }
    };
    if let Some(record) = records.get_mut(slot) {
        for address in addresses {
            if !record.addresses.contains(&address) {
                record.addresses.push(address);
            }
        }
    }
}

/// The attachments of a container in the order Docker ranks them: highest gateway priority first, then by
/// network name. The first network with a gateway gives the default route, and names are looked up in this order.
#[must_use]
pub fn ranked<'a>(state: &'a NetState, container: &str) -> Vec<&'a Endpoint> {
    let mut own = state.endpoints_of(container);
    own.order_by(|a, b| {
        b.gw_priority
            .cmp(&a.gw_priority)
            .then_with(|| a.network.cmp(&b.network))
    });
    own
}

/// Builds the DNS view of one container from the whole network state.
///
/// `dns_servers` are the container's `--dns` values (already checked); `host_resolvers` the name servers of the
/// engine host's `resolv.conf`, unfiltered.
#[must_use]
pub fn dns_view(
    state: &NetState,
    container: &str,
    dns_servers: &[IpAddr],
    host_resolvers: &[IpAddr],
) -> DnsView {
    let mut view = DnsView {
        upstream: if dns_servers.is_empty() {
            host_resolvers.to_vec()
        } else {
            dns_servers.to_vec()
        },
        ..DnsView::default()
    };
    for own in ranked(state, container) {
        let Some(network) = state.network(&own.network) else {
            continue;
        };
        view.forward |= !network.internal;
        if network.is_default_bridge() {
            continue;
        }
        let mut members: Vec<&Endpoint> = state
            .endpoints
            .iter()
            .filter(|e| e.network == network.name)
            .collect();
        members.order_by_key(|e| e.joined);
        let mut zone = Zone {
            network: network.name.clone(),
            records: Vec::new(),
            reverse: Vec::new(),
        };
        for member in &members {
            for name in names_of(member) {
                add(&mut zone.records, name, member.addresses());
            }
            let full = format!("{}.{}", member.container_name, network.name);
            zone.reverse
                .extend(member.addresses().map(|address| (address, full.clone())));
        }
        // A legacy link is a private name: only the container that declared it can ask for it.
        for link in &own.links {
            if let Some(target) = members.iter().find(|e| e.container_name == link.target) {
                add(
                    &mut zone.records,
                    link.alias.to_ascii_lowercase(),
                    target.addresses(),
                );
            }
        }
        view.zones.push(zone);
    }
    view
}

fn lookup<'a>(view: &'a DnsView, name: &str) -> Option<&'a NameRecord> {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    view.zones.iter().find_map(|zone| {
        let suffix = format!(".{}", zone.network.to_ascii_lowercase());
        let bare = name.strip_suffix(&suffix).unwrap_or(&name);
        zone.records
            .iter()
            .find(|record| record.name == name || record.name == bare)
    })
}

/// Decides one question for one container, as Docker's embedded server does.
///
/// A name on one of the container's user-defined networks is answered from the first network that has it, with
/// every address of the family asked for; `turn` rotates the list, so that a caller counting its answers spreads
/// clients over the containers behind a shared alias. A name with addresses but none of that family is answered
/// with no records. A reverse lookup of a container's address gives `<name>.<network>`. Everything else is
/// passed on, or fails if the container's networks are all internal.
#[must_use]
pub fn answer(view: &DnsView, question: &Question, turn: usize) -> Answer {
    let elsewhere = if view.forward {
        Answer::Forward
    } else {
        Answer::ServFail
    };
    let rotated = |mut list: Vec<IpAddr>| {
        if !list.is_empty() {
            let by = turn % list.len();
            list.rotate_left(by);
        }
        list
    };
    let family = |name: &str, v4: bool| match lookup(view, name) {
        None => elsewhere.clone(),
        Some(record) => {
            let wanted: Vec<IpAddr> = record
                .addresses
                .iter()
                .copied()
                .filter(|a| a.is_ipv4() == v4)
                .collect();
            if wanted.is_empty() {
                Answer::NoData
            } else {
                Answer::Addresses(rotated(wanted))
            }
        }
    };
    match question {
        Question::A(name) => family(name, true),
        Question::Aaaa(name) => family(name, false),
        Question::Ptr(address) => {
            let names: Vec<String> = view
                .zones
                .iter()
                .flat_map(|zone| zone.reverse.iter())
                .filter(|(known, _)| known == address)
                .map(|(_, name)| name.clone())
                .collect();
            if names.is_empty() {
                elsewhere
            } else {
                Answer::Names(names)
            }
        }
        Question::Other(_) => elsewhere,
    }
}
