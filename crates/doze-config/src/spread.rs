//! The ports of a stack that would have names, where it has none: with names each block has an address of its own, so two
//! databases are both at 5432, and a doze.hcl says nothing to keep them apart. At 127.0.0.1 each needs another port, and
//! a stack that starts on one machine must start on the next: the second block to want a port is given the next free one,
//! and its address, its `url` and what other blocks read of it follow.
//!
//! A web server's image at 80 is moved too, to 8080: at its name doze's front door leads there, and on 127.0.0.1 that port is
//! the front door's own, or one the system keeps from its users.
//!
//! Who keeps a port does not depend on what runs: first the ports a person fixed (an app's, a service's, a
//! `host_port`), then the others, in the order the file declares them.

use crate::model::{Config, Kind};
use crate::modules::Modules;
use crate::ports::loopback_port;
use std::collections::{BTreeMap, BTreeSet};

/// A block's port, before and after.
enum Slot {
    Instance(usize),
    Service(usize),
    Container(usize),
}

/// Gives each block of `cfg` a port no other has, and says of each that moved where it is now. `skip` are the names of the
/// blocks that take no port here: those turned off, and shared containers.
pub(crate) fn apart(
    cfg: &mut Config,
    skip: &BTreeSet<String>,
    modules: &dyn Modules,
) -> Vec<String> {
    let mut slots = Vec::new();
    for (n, i) in cfg.instances.iter().enumerate() {
        slots.push((
            i.kind() == Kind::App,
            i.name.clone(),
            i.port,
            Slot::Instance(n),
        ));
    }
    for (n, s) in cfg.services.iter().enumerate() {
        slots.push((true, s.name.clone(), s.port, Slot::Service(n)));
    }
    for (n, c) in cfg.containers.iter().enumerate() {
        slots.push((c.host_port, c.name.clone(), c.port, Slot::Container(n)));
    }
    slots.retain(|(_, name, port, _)| *port > 0 && !skip.contains(name));
    // A `listen` is an address the person wrote whole: it stays, and so does its port.
    let listens = cfg
        .instances
        .iter()
        .filter_map(|i| loopback_port(&i.listen));
    let mut taken: BTreeMap<u16, String> = listens
        .map(|p| (p, "a block's listen address".into()))
        .collect();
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
    let wanted: BTreeSet<u16> = slots.iter().map(|(_, _, p, _)| *p).collect();
    let mut said = Vec::new();
    for fixed in [true, false] {
        for (_, name, port, slot) in slots.iter().filter(|s| s.0 == fixed) {
            let why = match taken.get(port) {
                Some(holder) => {
                    format!(
                        "which is {holder}'s: without .doze names both would be at 127.0.0.1:{port}"
                    )
                }
                None if !fixed && *port < 1024 => {
                    "a port below 1024, which it can only have with .doze names".to_owned()
                }
                None => {
                    taken.insert(*port, name.clone());
                    continue;
                }
            };
            let free = |p: &u16| !wanted.contains(p) && !taken.contains_key(p);
            if let Some(next) = (above(*port)..=u16::MAX).find(free) {
                said.push(format!("{name} is at port {next} here, not {port}, {why}"));
                taken.insert(next, name.clone());
                move_to(cfg, slot, next);
            }
        }
    }
    said
}

/// Where to look for another port than `port`: past it, and past those a system keeps from its users (80 is 8080 then).
fn above(port: u16) -> u16 {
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
    };
    if let Some(p) = place {
        *p = port;
    }
}
