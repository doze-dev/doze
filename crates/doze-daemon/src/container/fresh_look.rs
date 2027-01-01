//! Which ports a container listens on now, asked for whoever waits for its port on its first start. The containers engine
//! looks for itself twice a minute at one that is ready, and has no request that makes it look: an app would start up to half
//! a minute after its database is there. So the list is read in the container, where the kernel keeps it, with its own `cat`.
//!
//! | Who waits                                                   | What asks                                  |
//! |-------------------------------------------------------------|--------------------------------------------|
//! | what needs it, in its stack (`first_port.rs`)               | its wait, every [`AGAIN`]                  |
//! | what needs a shared one, in another stack (`share/answer.rs`) | each `share.ready` of it                 |
//! | a `doze up` that would cut it (`data.rs`)                   | each `data` of it                          |
//! | nobody                                                      | nothing: the slow look of `first_port.rs`  |
//!
//! Many may wait: they share one look. An image without `cat` cannot be read so; the engine is then asked for a sample of
//! what its containers use, with which it looks at their ports too, if ten seconds have gone by since it last did.

use super::first_run::run_of;
use super::main_port::listens;
use super::{ContainerPlanner, engine};
use doze_containers_proto::control::{Answer, ContainerPhase, ContainerView, Exec, Op};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The least time between two looks, and between two that cannot read the list.
const AGAIN: Duration = Duration::from_millis(400);
const AGAIN_BLIND: Duration = Duration::from_secs(5);
/// How long the container may take to say.
const WITHIN: Duration = Duration::from_secs(3);
/// The most that is read of the list, which begins with the ports that listen.
const MOST: u64 = 1 << 20;
/// Where the kernel keeps it.
const LISTS: [&str; 2] = ["/proc/net/tcp", "/proc/net/tcp6"];

/// The last look.
#[derive(Debug, Default)]
pub(super) struct Looked {
    at: Option<Instant>,
    /// It could not read the list.
    blind: bool,
}

impl Looked {
    fn is_due(&self) -> bool {
        let least = if self.blind { AGAIN_BLIND } else { AGAIN };
        self.at.is_none_or(|at| at.elapsed() >= least)
    }
}

impl ContainerPlanner {
    /// Looks at its ports for one who waits for them, while nothing listens on its own (blocking, for a moment).
    pub(crate) fn looks_now(&self) {
        // Before its check has passed its start is waited for, which looks for itself (`ready.rs`).
        let passed = [&self.began.passed, &self.began.by_port];
        let passed = passed.iter().any(|p| p.load(Ordering::Relaxed));
        if !passed || self.why_at_work().is_none() {
            return;
        }
        // One that does not run is not started for a look.
        if !doze_containers_client::daemon_runs(&self.socket) {
            return;
        }
        // Another one who waits is at it.
        let Ok(mut looked) = self.began.looked.try_lock() else {
            return;
        };
        if looked.is_due() {
            looked.blind = !self.reads_ports();
            looked.at = Some(Instant::now());
        }
    }

    /// `v` with the ports on which it listens now, when its block names none: the engine looks at those of one that publishes
    /// nothing in its first seconds alone. As it is when they cannot be read, and when the block names one.
    pub(super) fn with_ports(&self, mut v: ContainerView) -> ContainerView {
        let runs = v.phase == ContainerPhase::Running;
        if self.port().is_some() || !runs || self.its_ports().is_empty() {
            return v;
        }
        let there = || engine::found(&self.socket, &self.want).ok().flatten();
        let same = |now: &ContainerView| run_of(now) == run_of(&v);
        let Some(open) = listening(&self.socket, &v.id) else {
            // The engine looks at them with a sample of what its containers use.
            let _ = engine::usage(&self.socket);
            return there().filter(same).unwrap_or(v);
        };
        // What was read is of the run that is there before and after.
        let is_its = there().is_some_and(|now| same(&now));
        v.listening = is_its.then(|| open.into_iter().collect());
        v
    }

    /// `false`: the list could not be read in the container.
    fn reads_ports(&self) -> bool {
        if self.port().is_none() {
            self.looks_at_ports();
            return true;
        }
        let Ok(Some(before)) = engine::found(&self.socket, &self.want) else {
            return true;
        };
        if before.phase != ContainerPhase::Running {
            return true;
        }
        let Some(open) = listening(&self.socket, &before.id) else {
            let _ = engine::usage(&self.socket);
            self.looks_at_ports();
            return false;
        };
        let mut seen = before;
        if self.port().is_some_and(|port| open.contains(&port)) {
            // What was read is of the run that is there before and after.
            let after = engine::found(&self.socket, &self.want).ok().flatten();
            let Some(after) = after.filter(|v| run_of(v) == run_of(&seen)) else {
                return true;
            };
            seen = after;
            if self.port().is_some_and(|port| !listens(&seen, port)) {
                seen.listening = Some(open.into_iter().collect());
            }
        }
        if let Err(e) = self.opened_since(&seen) {
            self.says(&e);
        }
        true
    }
}

/// Whether others reach one of `ports` of the container that is up in `v`, looked at now; `None`: nobody can tell.
pub(super) fn is_heard(socket: &Path, v: &ContainerView, ports: &[u16]) -> Option<bool> {
    match listening(socket, &v.id) {
        Some(open) => Some(ports.iter().any(|port| open.contains(port))),
        None => {
            let heard = || ports.iter().any(|port| listens(v, *port));
            v.listening.as_ref().map(|_| heard())
        }
    }
}

/// The TCP ports on which others reach the container `id`; `None`: it could not say.
fn listening(socket: &Path, id: &str) -> Option<BTreeSet<u16>> {
    let mut c = engine::connect_within(socket, WITHIN).ok()?;
    c.give_up_at(Instant::now() + WITHIN);
    let argv = std::iter::once("cat").chain(LISTS).map(str::to_owned);
    let asked = c.call(Op::ContainerExec(Box::new(Exec {
        container: id.to_owned(),
        argv: argv.collect(),
        env: Vec::new(),
        user: None,
        working_dir: None,
        // So the list comes as plain text, and not in frames.
        tty: true,
    })));
    let Ok(Answer::Stream(ticket)) = asked else {
        return None;
    };
    let stream = c.open(&ticket).ok()?;
    stream.set_read_timeout(Some(WITHIN)).ok()?;
    let mut said = Vec::new();
    // Cut short it is judged by what came.
    let _ = (&stream).take(MOST).read_to_end(&mut said);
    ports(&String::from_utf8_lossy(&said))
}

/// The ports in the kernel's list `said` that listen, on more than the loopback; `None`: that is no such list.
fn ports(said: &str) -> Option<BTreeSet<u16>> {
    said.contains("local_address").then(|| {
        let mut open = BTreeSet::new();
        for line in said.lines() {
            let mut words = line.split_whitespace().skip(1);
            let (Some(at), _, Some(state)) = (words.next(), words.next(), words.next()) else {
                continue;
            };
            let Some((address, port)) = at.split_once(':').filter(|_| state == LISTENS) else {
                continue;
            };
            if let Ok(port) = u16::from_str_radix(port, 16)
                && !is_loopback(address)
            {
                open.insert(port);
            }
        }
        open
    })
}

/// How the list says that one listens.
const LISTENS: &str = "0A";

/// Each four bytes of an address are written as one number of a little-endian machine.
fn is_loopback(address: &str) -> bool {
    const V6: &str = "00000000000000000000000001000000";
    const V4_IN_V6: &str = "0000000000000000FFFF0000";
    let v4 = address.strip_prefix(V4_IN_V6).unwrap_or(address);
    address == V6 || v4.len() == 8 && v4.ends_with("7F")
}

#[cfg(test)]
#[path = "fresh_look_tests.rs"]
mod tests;
