//! Where a project that runs was told that a container is, said by the project when it asks again. It is of use when the
//! record is gone: its apps were wired with that address, and a container that comes back at another port is out of their
//! reach until they are started again. What the record says comes first, always.

use super::listed::nobody_has;
use super::reached::is_name;
use super::store::{Shared, Users};
use doze_bind::Addressing;
use doze_config::split_host_port;
use doze_order::Keyed;
use std::collections::BTreeMap;

/// The ports of one, on 127.0.0.1 or at its name: a project is told all of them the same way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Recalled {
    here: Ports,
    named: Ports,
    /// Every name leads to 127.0.0.1, so no two have one port, at whatever names.
    one_address: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Ports {
    main: Option<u16>,
    beside: BTreeMap<String, u16>,
}

impl Recalled {
    /// As a project says it: the address it was told, and those of the other ports by name. What is no address that this
    /// daemon could have told says nothing.
    pub(super) fn of(
        address: &str,
        ports: &BTreeMap<String, String>,
        names: Addressing,
    ) -> Recalled {
        let on = |at: &str, wanted: fn(&str, &str) -> bool| {
            let (host, port) = split_host_port(at)?;
            wanted(at, &host).then_some(())?;
            port.parse().ok().filter(|p| *p != 0)
        };
        let all = |wanted: fn(&str, &str) -> bool| Ports {
            main: on(address, wanted),
            beside: ports
                .iter()
                .filter_map(|(name, at)| Some((name.clone(), on(at, wanted)?)))
                .keyed(),
        };
        Recalled {
            here: all(|_, host| host == doze_bind::LOOPBACK.to_string()),
            named: all(|at, _| is_name(at)),
            one_address: names == Addressing::Shared,
        }
    }

    /// Whether that was at a port on 127.0.0.1, or at the name; `None`: it was told nothing.
    pub(super) fn by_port(&self) -> Option<bool> {
        let has = |p: &Ports| p.main.is_some() || !p.beside.is_empty();
        (has(&self.here) || has(&self.named)).then(|| has(&self.here))
    }

    /// Fills in for the container `name` what the record does not say. A port of another container is not taken from it.
    /// One that was `made` anew for this ask has the port even when a program has it now, and is then not available, as after a
    /// crash; one that others use already gets only what is free.
    pub(super) fn fill(&self, users: &mut Users, name: &str, made: bool) {
        let others = users.iter().filter(|(n, _)| *n != name);
        let taken: Vec<u16> = others
            .flat_map(|(_, s)| {
                let named = s.at_name().filter(|_| self.one_address);
                s.on_loopback().chain(named)
            })
            .collect();
        let Some(s) = users.get_mut(name) else {
            return;
        };
        let here = |p: &u16| !taken.contains(p) && (made || nobody_has(*p));
        // At an address of its own no other has it.
        let named = |p: &u16| !self.one_address || here(p);
        s.port = s.port.or(self.here.main.filter(here));
        s.named = s.named.or(self.named.main.filter(named));
        let Shared {
            ports, named_ports, ..
        } = s;
        for (p, port) in self.here.beside.iter().filter(|(_, port)| here(port)) {
            ports.entry(p.clone()).or_insert(*port);
        }
        for (p, port) in self.named.beside.iter().filter(|(_, port)| named(port)) {
            named_ports.entry(p.clone()).or_insert(*port);
        }
    }
}

#[cfg(all(test, unix))]
#[path = "recalled_tests.rs"]
mod tests;
