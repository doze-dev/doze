//! The ports of a stack that would have names, where it has none: with names each block has an address of its own, so two
//! databases are both at 5432, and a doze.hcl says nothing to keep them apart. At 127.0.0.1 each needs another port, and
//! a stack that starts on one machine must start on the next: the second block to want a port is given the next free one,
//! and its address, its `url` and what other blocks read of it follow.
//!
//! A web server's image at 80 is moved too, to 8080: at its name doze's front door leads there, and on 127.0.0.1 that port is
//! the front door's own, or one the system keeps from its users.
//!
//! A port that a block is given is one no other program has on this machine. While the stack runs its own daemon has them, so
//! what it gave is on record, and whoever reads doze.hcl then finds the same ([`PortsHere`]). The next daemon gives the same
//! again, but for a port that another program has by then: a block does not move because another left the file, not even to
//! the port it asked for, for whoever used the one that left still goes there. Only one that a person fixed takes its own
//! once it is free, and that is said. A port that the file names is never moved for another program's sake: its start says
//! who has it.
//!
//! Who keeps a port among the blocks does not depend on what runs: first the ports a person fixed (an app's, a service's, a
//! `host_port`), then the main ports of the others, then a container's `port` blocks, each in the order the file declares
//! them. So a page beside one container never moves the database of another.

use crate::host::{Host, PortsHere};
use crate::model::{Config, Kind, Transport};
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
    protocol: Transport,
    pub(crate) slot: Slot,
}

impl Wanted {
    /// How the record names it.
    fn key(&self) -> String {
        format!("{} {}", self.port, self.what)
    }

    /// The port the last daemon gave it instead of its own. One that it is never given is none: a record can be damaged.
    fn given(&self, here: &PortsHere) -> Option<u16> {
        let given = here.given.get(&self.key()).copied();
        given.filter(|p| *p >= above(self.port))
    }

    /// What to write to have it at its own port.
    fn fixed_by(&self) -> String {
        match self.slot {
            Slot::Container(_) | Slot::Beside(..) => format!("host_port = {}", self.port),
            Slot::Instance(_) | Slot::Service(_) => {
                format!("listen = \"127.0.0.1:{}\"", self.port)
            }
        }
    }
}

/// Every port of `cfg` that can be moved, or was fixed, but for those of the blocks `skip`, which take none here: those
/// turned off, and shared containers.
pub(crate) fn wanted(cfg: &Config, skip: &BTreeSet<String>) -> Vec<Wanted> {
    let main = |fixed: bool, name: &str, port: u16, slot: Slot| Wanted {
        turn: if fixed { Turn::Fixed } else { Turn::Main },
        block: name.to_owned(),
        what: name.to_owned(),
        port,
        protocol: Transport::Tcp,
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
            protocol: p.protocol,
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
    host: &dyn Host,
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
    let here = host.ports_here(std::path::Path::new(&cfg.data_dir));
    let its = |w: &Wanted| w.given(&here);
    let kept: BTreeSet<u16> = all.iter().filter_map(its).distinct();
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
                    let stays = its(w).filter(|_| turn != Turn::Fixed).filter(|p| {
                        let own = here.runs || !here.look;
                        let has = || host.someone_has(*p, w.protocol);
                        !numbers.contains(p) && !taken.contains_key(p) && (own || !has())
                    });
                    said.extend(its(w).map(|was| left_free(w, was, stays.is_some())));
                    taken.insert(stays.unwrap_or(*port), w.block.clone());
                    if let Some(p) = stays {
                        cfg.moved_ports.insert(w.key(), p);
                        move_to(cfg, &w.slot, p);
                    }
                    continue;
                }
            };
            // What another block here was given is that one's still, whoever chooses first.
            let free = |p: &u16| {
                let anothers = kept.contains(p) && its(w) != Some(*p);
                !numbers.contains(p) && !taken.contains_key(p) && !anothers
            };
            if let Some((next, others)) = next_for(w, &here, host, free) {
                let others = others_said(&others);
                said.push(format!(
                    "{what} is at port {next} here, not {port}, {why}{others}"
                ));
                taken.insert(next, w.block.clone());
                cfg.moved_ports.insert(w.key(), next);
                move_to(cfg, &w.slot, next);
            }
        }
    }
    said
}

/// The port `w` gets instead of its own, of those `free` among the blocks, and the ones before it that other programs have.
fn next_for(
    w: &Wanted,
    here: &PortsHere,
    host: &dyn Host,
    free: impl Fn(&u16) -> bool,
) -> Option<(u16, Vec<u16>)> {
    let all = || (above(w.port)..=u16::MAX).filter(&free);
    // The daemon that runs has those it gave, one of a block that left the file too, and lets go of them first.
    let own = |p: &u16| here.runs && here.given.values().any(|g| g == p);
    let others = |p: &u16| here.look && !own(p) && host.someone_has(*p, w.protocol);
    let next = w
        .given(here)
        .filter(|p| free(p) && !others(p))
        .or_else(|| all().find(|p| !others(p)))
        .or_else(|| all().next())?;
    let before = all().take_while(|p| *p < next);
    Some((next, before.filter(others).collect()))
}

/// The port `w` asks for is free, and it was at `was` until now, where it `stays` or not.
fn left_free(w: &Wanted, was: u16, stays: bool) -> String {
    let (what, port) = (&w.what, w.port);
    match stays {
        true => format!(
            "{what} stays at port {was} here, not {port}, which was another's: whoever used that one may still go there. {} moves it",
            w.fixed_by()
        ),
        false => format!("{what} is at port {port} here again, and no longer at {was}"),
    }
}

fn others_said(ports: &[u16]) -> String {
    let all: Vec<String> = ports.iter().map(u16::to_string).collect();
    match all.as_slice() {
        [] => String::new(),
        [one] => format!("; another program has {one}"),
        all => format!("; other programs have {}", all.join(", ")),
    }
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
