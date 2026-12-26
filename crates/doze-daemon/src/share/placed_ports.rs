//! Where a shared container's ports beside its main one are: at its name each has its own number, and on 127.0.0.1 that
//! one or a free one, on the record from then on. There they stay for as long as somebody was told, as the main one does.

use super::listed::nobody_has;
use super::shares::Shares;
use super::store::Users;
use doze_bind::Addressing;
use doze_config::Instance;
use doze_config::model::ContainerPort;
use doze_fs::fs::Fs;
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
    let told = users.get(key).filter(|s| !s.projects.is_empty());
    let mut told = told.map(|s| s.ports.clone()).unwrap_or_default();
    // One that its settings have no more.
    told.retain(|name, _| ports.iter().any(|p| p.name == *name));
    if let Some(busy) = told.values().find(|p| !nobody_has(**p)) {
        return Ok(Err(*busy));
    }
    let mut placed = Ports::default();
    if addressing == Addressing::Own {
        placed.at = ports.iter().map(|p| (p.name.clone(), p.port)).collect();
        placed.beside.clone_from(&told);
    } else {
        for p in ports {
            let port = match told.get(&p.name) {
                Some(port) => *port,
                None => {
                    let mut mine: Vec<u16> =
                        placed.at.values().chain(told.values()).copied().collect();
                    mine.push(main);
                    choose(users, key, p, &mine)?
                }
            };
            placed.at.insert(p.name.clone(), port);
        }
        told.clone_from(&placed.at);
    }
    if let Some(s) = users.get_mut(key) {
        s.ports = told;
    }
    Ok(Ok(placed))
}

/// A port on 127.0.0.1 for `p` of `key` that nobody was told: the one it had, its own, or a free one. Never one of `mine`.
fn choose(users: &Users, key: &str, p: &ContainerPort, mine: &[u16]) -> Result<u16, String> {
    let had = users.get(key).and_then(|s| s.ports.get(&p.name)).copied();
    let others = |port: &u16| {
        let mut all = users.iter();
        all.any(|(k, s)| {
            let named = s.named == Some(*port);
            let its = |(name, at): (&String, &u16)| at == port && (k != key || *name != p.name);
            named && k != key || s.port == Some(*port) || s.ports.iter().any(its)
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
