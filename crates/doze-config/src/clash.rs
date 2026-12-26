//! Two blocks of one doze.hcl at one port: said with both names, and with a port that no block has, so that a person can
//! change the file at once. Whether another program of this machine is at that port is not asked: `doze lint` finds the
//! same on every machine.
//!
//! With `names = false` it is a mistake. With names each block has an address of its own, and the stack runs. A 127.0.0.1
//! port is still one block's alone, so a `host_port` that another block fixes too is a warning. Two apps at one `port` are
//! none: they have 127.0.0.1 from habit, when nothing else has it (docs/containers/addresses.md).

use crate::attrs::{instance_addr, join_host_port};
use crate::error::{At, Result};
use crate::model::{Config, Instance, Kind};
use crate::modules::Modules;
use crate::ports::{fixed, loopback_port};
use crate::spread::{Slot, Turn, Wanted, above};
use crate::validate::{extra_listeners, join};
use doze_hcl::value::quote::go_quote;
use doze_order::Distinct;
use std::collections::{BTreeMap, BTreeSet};

/// Who is at an address.
#[derive(Clone)]
struct User {
    /// As it is said: `"db"`, `port "web" of "queue"`.
    said: String,
    block: String,
    /// What gives it another port: `port`, `host_port`; `None` for one that nobody can set.
    argument: Option<&'static str>,
    /// The `port` block that it is written in; empty for the instance's own.
    inside: String,
}

impl User {
    /// What to write to have it at `port`.
    fn moved(&self, port: u16) -> Option<String> {
        let line = match self.argument? {
            "listen" => format!("listen = \"127.0.0.1:{port}\""),
            argument => format!("{argument} = {port}"),
        };
        Some(match self.inside.is_empty() {
            true => format!("give {} {line}", go_quote(&self.block)),
            false => format!(
                "write {line} in {} of {}",
                self.inside,
                go_quote(&self.block)
            ),
        })
    }
}

/// The ports a new one is chosen past: every one that a block has or wants.
struct Free(BTreeSet<u16>);

impl Free {
    fn of(cfg: &Config, modules: &dyn Modules) -> Free {
        let of_one = |i: &Instance| {
            let mut all: Vec<u16> = fixed(i, false).iter().map(|f| f.port).collect();
            all.push(i.port);
            all.extend(i.ports.iter().map(|p| p.port));
            if i.kind() == Kind::Module {
                let at = extra_listeners(i, modules);
                all.extend(at.keys().filter_map(|a| loopback_port(a)));
            }
            all
        };
        Free(cfg.instances.iter().flat_map(of_one).distinct())
    }

    /// One in place of `port`, which nobody is told of twice.
    fn instead_of(&mut self, port: u16) -> Option<u16> {
        let next = (above(port)..=u16::MAX).find(|p| !self.0.contains(p))?;
        self.0.insert(next);
        Some(next)
    }
}

/// Go's `validatePorts`: every enabled instance needs an address, and no two share one.
pub fn ports(cfg: &Config, modules: &dyn Modules) -> Result<()> {
    let mut addrs: BTreeMap<String, User> = BTreeMap::new();
    let mut errs: Vec<(String, Option<At>)> = Vec::new();
    let mut free = Free::of(cfg, modules);
    for d in cfg.instances.iter().filter(|d| d.enabled) {
        let addr = match instance_addr(d, modules) {
            Ok(a) => a,
            Err(e) => {
                errs.push((e, cfg.place(&d.name)));
                continue;
            }
        };
        if addr.is_empty() || cfg.defaults.names {
            continue;
        }
        for (a, user) in users(cfg, d, addr, modules) {
            if let Some(other) = addrs.get(&a) {
                let said = conflict(cfg, &a, other, &user, &mut free);
                errs.push((said, cfg.place(&d.name)));
                continue;
            }
            addrs.insert(a, user);
        }
    }
    join(errs)
}

/// The addresses of `d` without names, `addr` its own, and who is at each.
fn users(
    cfg: &Config,
    d: &Instance,
    addr: String,
    modules: &dyn Modules,
) -> BTreeMap<String, User> {
    let container = d.container().is_some();
    let user = |said: String, argument| User {
        said,
        block: d.name.clone(),
        argument,
        inside: String::new(),
    };
    let own = match container {
        _ if !d.listen.is_empty() => "listen",
        true => "host_port",
        false if d.shared().is_some() => "host_port",
        false => "port",
    };
    let mut uses = BTreeMap::from([(addr, user(go_quote(&d.name), Some(own)))]);
    // Without names but for this machine, the blocks were kept off them (`spread`); of two modules' the second moves
    // as it starts.
    if cfg.defaults.unnamed.is_some() {
        return uses;
    }
    let extra = extra_listeners(d, modules).into_iter();
    uses.extend(extra.map(|(at, said)| (at, user(said, None))));
    uses.extend(d.ports.iter().filter(|_| container).map(|p| {
        let said = format!("{} of {}", p.title(), go_quote(&d.name));
        let beside = User {
            inside: p.title(),
            ..user(said, Some("host_port"))
        };
        (join_host_port("127.0.0.1", &p.port.to_string()), beside)
    }));
    uses
}

fn conflict(cfg: &Config, addr: &str, one: &User, two: &User, free: &mut Free) -> String {
    let next = loopback_port(addr).and_then(|p| free.instead_of(p));
    let moved = next.and_then(|p| two.moved(p).or_else(|| one.moved(p)));
    let moved = match moved {
        Some(how) => format!("{how}, which no other block has"),
        None => "give each a port of its own".to_owned(),
    };
    let names = match cfg.defaults.wants_names() {
        true => "",
        false => {
            ", or take `names = false` out of the defaults block, so that each has a name and an address of its own"
        }
    };
    format!(
        "port conflict: {} and {} both use {addr} — {moved}{names}",
        one.said, two.said
    )
}

/// With names: each `host_port` that another block fixes on 127.0.0.1 too. `all` are the ports as the file has them, before
/// a machine without names moves any, so that this is said on every machine.
pub(crate) fn on_localhost(all: &[Wanted]) -> Vec<String> {
    let mut free = Free(all.iter().map(|w| w.port).distinct());
    let asked = |w: &Wanted| matches!(w.slot, Slot::Container(_) | Slot::Beside(..));
    let mut first: BTreeMap<u16, &Wanted> = BTreeMap::new();
    let mut said = Vec::new();
    for w in all.iter().filter(|w| w.turn == Turn::Fixed && w.port > 0) {
        let Some(one) = first.get(&w.port) else {
            first.insert(w.port, w);
            continue;
        };
        let Some(moves) = [w, *one].into_iter().find(|w| asked(w)) else {
            continue;
        };
        let such = free.instead_of(w.port);
        let such = such.map_or(String::new(), |p| {
            format!(", such as {p}, which no block has")
        });
        said.push(format!(
            "{} and {} both ask for 127.0.0.1:{}, which only one of them can have: give {} another host_port{such}",
            one.what, w.what, w.port, moves.what
        ));
    }
    said
}
