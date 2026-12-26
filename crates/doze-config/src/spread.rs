//! The ports of a stack that would have names, where it has none: with names each block has an address of its own, so two
//! databases are both at 5432, and a doze.hcl says nothing to keep them apart. At 127.0.0.1 each needs another port, and
//! a stack that starts on one machine must start on the next: the second block to want a port is given the next free one,
//! and its address, its `url` and what other blocks read of it follow.
//!
//! A web server's image at 80 is moved too, to 8080: at its name doze's front door leads there, and on 127.0.0.1 that port is
//! the front door's own, or one the system keeps from its users.
//!
//! Who keeps a port does not depend on what runs: first the ports a person fixed (an app's, a service's, a
//! `host_port`), then the main ports of the others, then a container's `port` blocks, each in the order the file declares
//! them. So a page beside one container never moves the database of another.

use crate::model::{Config, Kind};
use crate::modules::Modules;
use crate::ports::loopback_port;
use doze_order::{Distinct, Keyed};
use std::collections::{BTreeMap, BTreeSet};

/// Where a port is written.
pub(crate) enum Slot {
    Instance(usize),
    Service(usize),
    Container(usize),
    /// A container's `port` block, by its place in it.
    Beside(usize, usize),
}

/// Who chooses first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    Fixed,
    Main,
    Beside,
}

/// A port somebody wants: whose it is, and how that is said when it moves.
pub(crate) struct Wanted {
    pub(crate) turn: Turn,
    block: String,
    pub(crate) what: String,
    pub(crate) port: u16,
    pub(crate) slot: Slot,
}

/// Every port of `cfg` that can be moved, or was fixed, but for those of the blocks `skip`, which take none here: those
/// turned off, and shared containers.
pub(crate) fn wanted(cfg: &Config, skip: &BTreeSet<String>) -> Vec<Wanted> {
    let main = |fixed: bool, name: &str, port: u16, slot: Slot| Wanted {
        turn: if fixed { Turn::Fixed } else { Turn::Main },
        block: name.to_owned(),
        what: name.to_owned(),
        port,
        slot,
    };
    let mut all = Vec::new();
    for (n, i) in cfg.instances.iter().enumerate() {
        let app = i.kind() == Kind::App;
        all.push(main(app, &i.name, i.port, Slot::Instance(n)));
    }
    for (n, s) in cfg.services.iter().enumerate() {
        all.push(main(true, &s.name, s.port, Slot::Service(n)));
    }
    for (n, c) in cfg.containers.iter().enumerate() {
        all.push(main(c.host_port, &c.name, c.port, Slot::Container(n)));
        all.extend(c.ports.iter().enumerate().map(|(k, p)| Wanted {
            turn: match p.host_port {
                true => Turn::Fixed,
                false => Turn::Beside,
            },
            block: c.name.clone(),
            what: format!("{} of {}", p.title(), c.name),
            port: p.port,
            slot: Slot::Beside(n, k),
        }));
    }
    all.retain(|w| w.port > 0 && !skip.contains(&w.block));
    all
}

/// Gives each block of `cfg` a port no other has, and says of each that moved where it is now. `skip` is
/// [`wanted`]'s.
pub(crate) fn apart(
    cfg: &mut Config,
    skip: &BTreeSet<String>,
    modules: &dyn Modules,
) -> Vec<String> {
    let all = wanted(cfg, skip);
    // A `listen` is an address the person wrote whole: it stays, and so does its port.
    let listens = cfg
        .instances
        .iter()
        .filter_map(|i| loopback_port(&i.listen));
    let mut taken: BTreeMap<u16, String> = listens
        .map(|p| (p, "a block's listen address".into()))
        .keyed();
    // A module's other listeners (a schema registry's) are at ports nobody can set.
    for i in cfg
        .instances
        .iter()
        .filter(|i| i.kind() == Kind::Module && !skip.contains(&i.name))
    {
        let ports = crate::validate::extra_listeners(i, modules);
        for (at, whose) in ports {
            if let Some(port) = loopback_port(&at) {
                taken.entry(port).or_insert(whose);
            }
        }
    }
    let numbers: BTreeSet<u16> = all.iter().map(|w| w.port).distinct();
    let mut said = Vec::new();
    for turn in [Turn::Fixed, Turn::Main, Turn::Beside] {
        for w in all.iter().filter(|w| w.turn == turn) {
            let (what, port) = (&w.what, &w.port);
            let why = match taken.get(port) {
                Some(holder) => {
                    format!(
                        "which is {holder}'s: without .doze names both would be at 127.0.0.1:{port}"
                    )
                }
                None if turn != Turn::Fixed && *port < 1024 => {
                    "a port below 1024, which it can only have with .doze names".to_owned()
                }
                None => {
                    taken.insert(*port, w.block.clone());
                    continue;
                }
            };
            let free = |p: &u16| !numbers.contains(p) && !taken.contains_key(p);
            if let Some(next) = (above(*port)..=u16::MAX).find(free) {
                said.push(format!("{what} is at port {next} here, not {port}, {why}"));
                taken.insert(next, w.block.clone());
                move_to(cfg, &w.slot, next);
            }
        }
    }
    said
}

/// Where to look for another port than `port`: past it, and past those a system keeps from its users (80 is 8080 then).
pub(crate) fn above(port: u16) -> u16 {
    match port {
        443 => 8443,
        p if p < 1024 => p.saturating_add(8000),
        p => p.saturating_add(1),
    }
}

fn move_to(cfg: &mut Config, slot: &Slot, port: u16) {
    let place = match slot {
        Slot::Instance(n) => cfg.instances.get_mut(*n).map(|i| &mut i.port),
        Slot::Service(n) => cfg.services.get_mut(*n).map(|s| &mut s.port),
        Slot::Container(n) => cfg.containers.get_mut(*n).map(|c| &mut c.port),
        Slot::Beside(n, k) => cfg
            .containers
            .get_mut(*n)
            .and_then(|c| c.ports.get_mut(*k))
            .map(|p| &mut p.port),
    };
    if let Some(p) = place {
        *p = port;
    }
}
