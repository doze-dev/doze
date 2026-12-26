//! A stack's own name for a container it shares: `db.shop.doze`, beside the common `postgres-18.shared.doze`
//! (docs/port/containers/shared.md, "Its name in each stack"). This project's daemon holds it, for as long as it lives, and says only
//! that it is another name for the common one: where that leads is the word of the daemon that runs the container.

use super::hidden::say;
use doze_config::{join_host_port, split_host_port};
use doze_names::{Error, Name, Registry, Tier};
use doze_order::Keyed;
use std::collections::BTreeMap;

/// Where a project's apps reach a shared container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Own {
    pub(super) address: String,
    /// Who has the stack's own name for it, when another program does.
    pub(super) held: String,
}

impl Own {
    /// Where the project was told.
    pub(super) fn none(told: &str) -> Own {
        Own {
            address: told.to_owned(),
            held: String::new(),
        }
    }

    /// Each of its other `ports` where its project's apps reach it: at the host of [`Own::address`], when they were told a
    /// name.
    pub(super) fn ports(&self, told: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let host = split_host_port(&self.address).map(|(host, _)| host);
        let host = host.filter(|h| doze_names::in_zone(h));
        let at = |told: &String| {
            let port = split_host_port(told).map(|(_, port)| port);
            match (&host, port) {
                (Some(host), Some(port)) => join_host_port(host, &port),
                _ => told.clone(),
            }
        };
        told.iter().map(|(n, t)| (n.clone(), at(t))).keyed()
    }

    /// At `host`, which leads to the name in `told` from now on. Where it was told, when that is no name, `host` is none, or
    /// it cannot be had.
    pub(super) fn claimed(names: &Registry, host: &str, told: &str) -> Own {
        let named = split_host_port(told).filter(|(common, _)| doze_names::in_zone(common));
        let Some((common, port)) = named.filter(|_| !host.is_empty()) else {
            return Own::none(told);
        };
        let name = Name {
            host: host.to_owned(),
            tier: Tier::Qualified,
        };
        match names.also(&name, &common) {
            Ok(()) => Own::none(&join_host_port(host, &port)),
            Err(Error::Held { host, pid, owner }) => {
                let held = format!("{host} is held by {owner} (pid {pid})");
                say(&format!("{held}: {common} is used instead"));
                Own {
                    held,
                    ..Own::none(told)
                }
            }
            Err(e) => {
                say(&format!("{host}: {e}: {common} is used instead"));
                Own::none(told)
            }
        }
    }
}

#[cfg(all(test, unix))]
#[path = "own_name_tests.rs"]
mod tests;
