//! Where a shared container's ports beside its main one are: as the main one, by the same table ([`table`]), each with what
//! its projects were told of it on 127.0.0.1 and at the name.

use super::listed::{Place, nobody_has, table};
use super::shares::Shares;
use super::store::Users;
use doze_bind::Addressing;
use doze_config::Instance;
use doze_config::model::ContainerPort;
use doze_fs::fs::Fs;
use doze_order::Keyed;
use std::collections::BTreeMap;

/// Where the ports of one listen, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Ports {
    pub(super) at: BTreeMap<String, u16>,
    /// On 127.0.0.1 too, beside that.
    pub(super) beside: BTreeMap<String, u16>,
}

impl<F: Fs> Shares<F> {
    /// Where the ports beside the main one of `inst` listen, on the record from now on, `inst` being where
    /// [`Shares::place`] put it; or the port that its projects were told and something else has, and then nothing is changed.
    ///
    /// # Errors
    /// The record's, or there is no free port.
    pub(super) async fn place_ports(
        &self,
        name: &str,
        inst: &Instance,
        addressing: Addressing,
    ) -> Result<Result<Ports, u16>, String> {
        let (name, main, ports) = (name.to_owned(), inst.port, inst.ports.clone());
        self.blocking(move |me| {
            me.0.store
                .change(|users| place(users, &name, (main, &ports), addressing))
        })
        .await
    }

    /// The port on 127.0.0.1 that `p` of `name` gets beside its place at the name, on the record from now on.
    ///
    /// # Errors
    /// The record's, or there is no free port.
    pub(super) async fn port_beside(&self, name: &str, p: &ContainerPort) -> Result<u16, String> {
        let (name, p) = (name.to_owned(), p.clone());
        self.blocking(move |me| {
            me.0.store.change(|users| {
                let port = choose(users, &name, &p, &[])?;
                if let Some(s) = users.get_mut(&name) {
                    s.ports.insert(p.name.clone(), port);
                }
                Ok(port)
            })
        })
        .await
    }
}

/// [`Shares::place_ports`] of `key`, whose main port is at `main`.
fn place(
    users: &mut Users,
    key: &str,
    (main, ports): (u16, &[ContainerPort]),
    addressing: Addressing,
) -> Result<Result<Ports, u16>, String> {
    let all = places(users, key, (main, ports), addressing)?;
    if let Some(busy) = all.values().find_map(Place::busy) {
        return Ok(Err(busy));
    }
    let each = |of: fn(&Place) -> Option<u16>| -> BTreeMap<String, u16> {
        let its = all
            .iter()
            .filter_map(|(name, p)| Some((name.clone(), of(p)?)));
        its.keyed()
    };
    if let Some(s) = users.get_mut(key) {
        s.ports = each(|p| p.record.0);
        s.named_ports = each(|p| p.record.1);
    }
    Ok(Ok(Ports {
        at: each(|p| Some(p.port)),
        beside: each(|p| p.beside),
    }))
}

/// One of the `ports` that the projects of `key` were told, which something else has.
///
/// # Errors
/// There is no free port.
pub(super) fn busy(
    users: &Users,
    key: &str,
    ports: (u16, &[ContainerPort]),
    addressing: Addressing,
) -> Result<Option<u16>, String> {
    let all = places(users, key, ports, addressing)?;
    Ok(all.values().find_map(Place::busy))
}

/// Where each of `ports` of `key` listens, whose main port is at `main`. One that its settings have no more is nowhere.
fn places(
    users: &Users,
    key: &str,
    (main, ports): (u16, &[ContainerPort]),
    addressing: Addressing,
) -> Result<BTreeMap<String, Place>, String> {
    let used = users.get(key).filter(|s| !s.projects.is_empty());
    let told = |name: &str| {
        let on_loopback = used.and_then(|s| s.ports.get(name)).copied();
        (
            on_loopback,
            used.and_then(|s| s.named_ports.get(name)).copied(),
        )
    };
    let mut all: BTreeMap<String, Place> = BTreeMap::new();
    for p in ports {
        let free = || {
            let others = ports.iter().filter(|o| o.name != p.name);
            let others = others.flat_map(|o| <[Option<u16>; 2]>::from(told(&o.name)));
            let mut mine: Vec<u16> = others.flatten().collect();
            mine.extend(all.values().map(|at| at.port).chain([main]));
            choose(users, key, p, &mine)
        };
        let place = table(told(&p.name), p.port, addressing, free)?;
        all.insert(p.name.clone(), place);
    }
    Ok(all)
}

/// A port on 127.0.0.1 for `p` of `key` that nobody was told: the one it had, its own, or a free one. Never one of `mine`.
fn choose(users: &Users, key: &str, p: &ContainerPort, mine: &[u16]) -> Result<u16, String> {
    let had = users.get(key).and_then(|s| s.ports.get(&p.name)).copied();
    let others = |port: &u16| {
        let mut all = users.iter();
        all.any(|(k, s)| {
            let named = k != key && s.at_name().any(|at| at == *port);
            let its = |(name, at): (&String, &u16)| at == port && (k != key || *name != p.name);
            named || s.port == Some(*port) || s.ports.iter().any(its)
        })
    };
    let free = |port: &u16| !mine.contains(port) && !others(port) && nobody_has(*port);
    match had.into_iter().chain([p.port]).find(free) {
        Some(port) => Ok(port),
        None => doze_engine::ports::free_port().map_err(|e| format!("a free port: {e}")),
    }
}

#[cfg(test)]
#[path = "placed_ports_tests.rs"]
mod tests;
