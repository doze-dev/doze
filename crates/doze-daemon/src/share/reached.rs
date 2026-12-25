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
use super::{Shares, words};
use crate::{Daemon, Labels};
use doze_control::{ShareAsk, ShareProject};
use std::time::Duration;

/// How long the machine may take to say where a name leads, before it counts as not answering.
const ANSWERS: Duration = Duration::from_secs(5);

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
) -> Result<String, Refused> {
    let name = &ask.name;
    let Some(l) = d.label(name) else {
        return Ok(String::new());
    };
    let by_port = needs_port(d, shares, ask, project, &l).await;
    if by_port != shares.told_port(name, &project.dir) {
        let dir = project.dir.clone();
        shares.tell_port(name, dir, by_port).await?;
    }
    if !by_port {
        return Ok(at_name(&l));
    }
    let _turn = host.turn(name).await;
    let there = d.label(name).map(|l| l.localhost).unwrap_or_default();
    if !there.is_empty() {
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
) -> Result<(String, bool), Refused> {
    let Some(l) = d.label(&ask.name) else {
        return Ok((String::new(), false));
    };
    Ok(match needs_port(d, shares, ask, project, &l).await {
        true => (l.localhost.clone(), l.localhost.is_empty()),
        false => (at_name(&l), false),
    })
}

/// Whether `address` is at a `.doze` name.
pub(super) fn is_name(address: &str) -> bool {
    doze_config::split_host_port(address).is_some_and(|(host, _)| doze_names::in_zone(&host))
}

fn at_name(l: &Labels) -> String {
    doze_control::address::address(&l.domain, &l.endpoint)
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
    let Some(live) = d.inner.live.as_ref() else {
        return true;
    };
    let (zone, name) = (live.front().zone().clone(), l.domain.clone());
    let leads = d.heavy(move || zone.leads(&name));
    !matches!(tokio::time::timeout(ANSWERS, leads).await, Ok(Ok(true)))
}

/// Has the container `name`, which has an address of its own, listen on 127.0.0.1 too: where.
async fn listens(d: &Daemon, shares: &Shares, name: &str) -> Result<String, String> {
    let live = d.inner.live.as_ref().ok_or("this daemon has no front")?;
    let listed = shares.listed(name).await?;
    let listed = listed.ok_or_else(|| words::unknown(name))?;
    let inst = listed.settings.read()?.instance(name)?;
    let port = shares.beside(name, inst.port).await?;
    let front = live.front();
    front
        .beside(name, inst.protocol, port)
        .map_err(|e| format!("127.0.0.1:{port}: {e}"))?;
    let at = front.localhost(name);
    if let Some(l) = crate::write(&d.inner.labels).get_mut(name) {
        l.localhost.clone_from(&at);
    }
    Ok(at)
}

#[cfg(all(test, unix))]
#[path = "reached_tests.rs"]
mod tests;
