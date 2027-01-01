//! Where a project is told to reach a shared container: at its name, or at a port on 127.0.0.1.
//!
//! It is told the name only when an app of it can use one: the project has names on, and this machine leads the name to
//! the container. A machine that was never set up for doze's names, or whose names service does not answer, does not. Then,
//! as with names off, it is told a port on 127.0.0.1, and a container with an address of its own is made to listen there too.
//!
//! That is decided when the project starts, which is when it says its settings, and is on the record: its apps were wired
//! with it, so it stays until the next start, whatever becomes of the names meanwhile.

use super::answer::Refused;
use super::host::Host;
use super::recalled::Recalled;
use super::{Shares, words};
use crate::{Daemon, Labels};
use doze_bind::Addressing;
use doze_control::{ShareAsk, ShareProject};
use doze_module_proto::network::MAIN;
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::time::Duration;

/// How long the machine may take to say where a name leads, before it counts as not answering.
const ANSWERS: Duration = Duration::from_secs(5);

/// Where a project reaches a container.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct At {
    pub(super) address: String,
    /// Each of its other ports, by name.
    pub(super) ports: BTreeMap<String, String>,
}

/// Where `project` reaches the container it asks for, listening there from now on.
///
/// # Errors
/// It cannot use the name, and there can be no port for it; or the record's.
pub(super) async fn by(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    ask: &ShareAsk,
    project: &ShareProject,
) -> Result<At, Refused> {
    let name = &ask.name;
    let Some(l) = d.label(name) else {
        return Ok(At::default());
    };
    if has_no_port(shares, name).await {
        return Ok(At::default());
    }
    let by_port = needs_port(d, shares, ask, project, &l).await;
    if by_port != shares.told_port(name, &project.dir) {
        let dir = project.dir.clone();
        shares.tell_port(name, dir, by_port).await?;
    }
    if !by_port {
        return Ok(at_name(&l));
    }
    let _turn = host.turn(name).await;
    let there = d.label(name).map(|l| on_loopback(&l)).unwrap_or_default();
    if there.is_whole() {
        return Ok(there);
    }
    let at = listens(d, shares, name).await;
    at.map_err(|why| words::no_port(name, &project.name, &why).into())
}

/// What [`by`] would say, and whether that is a port nobody was told yet, which is empty here; nothing is changed.
///
/// # Errors
/// As [`by`]'s.
pub(super) async fn would_be(
    d: &Daemon,
    shares: &Shares,
    ask: &ShareAsk,
    project: &ShareProject,
) -> Result<(At, bool), Refused> {
    let Some(l) = d.label(&ask.name) else {
        return Ok((At::default(), false));
    };
    if has_no_port(shares, &ask.name).await {
        return Ok((At::default(), false));
    }
    Ok(match needs_port(d, shares, ask, project, &l).await {
        true => {
            let at = on_loopback(&l);
            let new = at.address.is_empty();
            (at, new)
        }
        false => (at_name(&l), false),
    })
}

/// What a project that runs says that it was told.
pub(super) fn recalled(d: &Daemon, ask: &ShareAsk) -> Recalled {
    let live = d.inner.live.as_ref();
    let names = live.map_or(Addressing::Off, |l| l.front().zone().addressing());
    Recalled::of(&ask.was, &ask.was_ports, names)
}

/// Whether `address` is at a `.doze` name.
pub(super) fn is_name(address: &str) -> bool {
    doze_config::split_host_port(address).is_some_and(|(host, _)| doze_names::in_zone(&host))
}

impl At {
    /// Every port of it is somewhere.
    fn is_whole(&self) -> bool {
        !self.address.is_empty() && self.ports.values().all(|at| !at.is_empty())
    }
}

fn at_name(l: &Labels) -> At {
    let ports = l.ports.iter();
    At {
        address: doze_control::address::address(&l.domain, &l.endpoint),
        ports: ports.map(|p| (p.name.clone(), p.address.clone())).keyed(),
    }
}

/// Where it is on 127.0.0.1; empty for a port that is not there.
fn on_loopback(l: &Labels) -> At {
    let ports = l.ports.iter();
    At {
        address: l.localhost.clone(),
        ports: ports.map(|p| (p.name.clone(), p.localhost.clone())).keyed(),
    }
}

/// Whether the container `name` has no `port`: nobody can connect to it, so it is nowhere, whatever names do. One whose
/// settings do not read is not said to.
async fn has_no_port(shares: &Shares, name: &str) -> bool {
    let listed = shares.listed(name).await.ok().flatten();
    listed.is_some_and(|l| l.settings.read().is_ok_and(|s| s.port() == 0))
}

/// Whether the name is of no use to `project`.
async fn needs_port(
    d: &Daemon,
    shares: &Shares,
    ask: &ShareAsk,
    project: &ShareProject,
    l: &Labels,
) -> bool {
    if ask.no_names || l.domain.is_empty() {
        return true;
    }
    if ask.settings.is_null() {
        // It runs, and asks for what it was told.
        return shares.told_port(&ask.name, &project.dir);
    }
    if let Some(by_port) = recalled(d, ask).by_port() {
        // The same, and it is not on the record any more.
        return by_port;
    }
    let Some(live) = d.inner.live.as_ref() else {
        return true;
    };
    let (zone, name) = (live.front().zone().clone(), l.domain.clone());
    let leads = d.heavy(move || zone.leads(&name));
    !matches!(tokio::time::timeout(ANSWERS, leads).await, Ok(Ok(true)))
}

/// Has the container `name`, which has an address of its own, listen on 127.0.0.1 too, with each port that does not yet:
/// where.
async fn listens(d: &Daemon, shares: &Shares, name: &str) -> Result<At, String> {
    let live = d.inner.live.as_ref().ok_or("this daemon has no front")?;
    let listed = shares.listed(name).await?;
    let listed = listed.ok_or_else(|| words::unknown(name))?;
    let inst = listed.settings.read()?.instance(name)?;
    let front = live.front();
    let there = front.localhosts(name);
    let listen = |listener: &str, carries, port: u16| {
        let listened = front.beside((name, listener), carries, port);
        listened.map_err(|e| format!("127.0.0.1:{port}: {e}"))
    };
    if !there.contains_key(MAIN) {
        let port = shares.beside(name, inst.port).await?;
        listen(MAIN, inst.protocol, port)?;
    }
    for p in inst.ports.iter().filter(|p| !there.contains_key(&p.name)) {
        let port = shares.port_beside(name, p).await?;
        listen(&p.name, p.protocol, port)?;
    }
    let mut labels = crate::write(&d.inner.labels);
    let l = labels.get_mut(name).ok_or_else(|| words::unknown(name))?;
    crate::ports_beside::opened(l, front, name);
    Ok(on_loopback(l))
}

#[cfg(all(test, unix))]
#[path = "reached_tests.rs"]
mod tests;
