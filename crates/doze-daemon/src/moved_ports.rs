//! The ports that the daemon gave the blocks of a stack without names instead of their own (doze-config's `spread`), on
//! record in its run folder. They were free when it started and are its own now, so whoever reads doze.hcl while it runs goes
//! by the record and not by what is free. The record stays when the daemon ends, and the next one gives the same again.
//!
//! | The record                   | A daemon runs     | Whoever reads doze.hcl                                      |
//! |------------------------------|-------------------|-------------------------------------------------------------|
//! | is that daemon's             | yes               | takes its ports, and looks for free ones for other blocks   |
//! | is an earlier one's          | no, or it starts  | takes those that nobody has now, and looks for the others   |
//! | is missing, or not whole     | yes               | takes the first by number: what it gave is not known        |
//! | is missing, or not whole     | no                | looks for free ones                                         |

use crate::LockHolder;
use crate::ctl::{self, RunDir};
use crate::listens::Listens;
use doze_config::host::PortsHere;
use doze_config::model::Transport;
use doze_order::TryKeyed;
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};

/// The last line of a record that is whole.
const END: &str = "end";

fn file(run: &RunDir) -> PathBuf {
    run.path().join("ports.given")
}

/// Writes down what `cfg` has this process give: a line that says who it is, then `<port> <key>` each, then the end.
///
/// # Errors
/// It cannot be written.
pub(crate) fn record(run: &RunDir, cfg: &doze_config::Config) -> std::io::Result<()> {
    let pid = std::process::id();
    let mark = doze_os::identity::mark(pid).unwrap_or_default();
    let mut text = format!("{pid} {mark}\n");
    for (key, port) in &cfg.moved_ports {
        text.push_str(&format!("{port} {key}\n"));
    }
    text.push_str(END);
    text.push('\n');
    // Whoever reads it meanwhile finds the old one or this one, never a part.
    let new = file(run).with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, file(run))
}

/// A record that is whole.
struct Given {
    pid: u32,
    mark: String,
    ports: BTreeMap<String, u16>,
}

fn given(run: &RunDir) -> Option<Given> {
    let text = std::fs::read_to_string(file(run)).ok()?;
    let (who, rest) = text.split_once('\n')?;
    let ports = rest.strip_suffix('\n')?.strip_suffix(END)?;
    let one = |l: &str| {
        let (port, key) = l.split_once(' ')?;
        Some((key.to_owned(), port.parse().ok()?))
    };
    let (pid, mark) = who.split_once(' ').unwrap_or((who, ""));
    Some(Given {
        pid: pid.parse().ok()?,
        mark: mark.to_owned(),
        ports: ports.lines().map(|l| one(l).ok_or(())).try_keyed().ok()?,
    })
}

/// The ports here, for the stack whose state is in `data_dir`.
#[must_use]
pub fn here(data_dir: &Path) -> PortsHere {
    let run = RunDir::of(data_dir);
    // A pid file says little: after a power cut its number may be any program's.
    let holder = crate::lock_holder(data_dir);
    match given(&run) {
        Some(g) => PortsHere {
            runs: g.is_of(&holder),
            given: g.ports,
            look: true,
        },
        None => PortsHere {
            look: matches!(holder, LockHolder::Nobody | LockHolder::Unknown) && !ctl::running(&run),
            ..PortsHere::default()
        },
    }
}

impl Given {
    /// The daemon that holds the stack's lock wrote it.
    fn is_of(&self, holder: &LockHolder) -> bool {
        match holder {
            LockHolder::Named { pid, mark } => {
                *pid == self.pid && mark.as_ref().is_none_or(|m| *m == self.mark)
            }
            // It does not say who it is.
            LockHolder::Unnamed => {
                let same = |now: String| self.mark.is_empty() || now == self.mark;
                doze_os::process::alive(self.pid)
                    && doze_os::identity::mark(self.pid).is_none_or(same)
            }
            LockHolder::Nobody | LockHolder::Unknown => false,
        }
    }
}

/// How long lies between two looks at a port that is in use.
const BETWEEN: std::time::Duration = std::time::Duration::from_millis(30);

/// Whether some program listens at `port` of 127.0.0.1 or `::1`, or of every address of this machine. It is so when it is seen
/// twice: a program that only tries whether it could have the port is gone by the second look.
#[must_use]
pub fn someone_has(port: u16, protocol: Transport) -> bool {
    has(Listens::lately(), port, protocol) && {
        std::thread::sleep(BETWEEN);
        has(Listens::now(), port, protocol)
    }
}

fn has(listens: Option<Listens>, port: u16, protocol: Transport) -> bool {
    let Some(l) = listens else {
        return tried(port, protocol);
    };
    let tcp = || l.tcp.contains(&port) || (l.own && answers(port));
    let udp = || {
        l.udp.contains(&port) || (l.own && in_use(&UdpSocket::bind((doze_bind::LOOPBACK, port))))
    };
    match protocol {
        Transport::Tcp => tcp(),
        Transport::Udp => udp(),
        Transport::Both => tcp() || udp(),
    }
}

/// Another person's program, or the system's, takes connections there. One of this person's is not asked: it may be a
/// front of doze's, and wake what is behind it.
fn answers(port: u16) -> bool {
    let one = (doze_bind::LOOPBACK, port).into();
    [one, doze_bind::localhost::beside(port)].iter().any(|at| {
        let c = std::net::TcpStream::connect_timeout(at, std::time::Duration::from_millis(200));
        // The system may give this end that very port, and then it has reached itself.
        c.is_ok_and(|c| c.local_addr().ok() != c.peer_addr().ok())
    })
}

/// The same where the system does not say who listens. The port is bound for that, never listened at, and let go of at once.
/// Another doze that looks in that moment finds it in use, so it is only when it is so at every one of some looks.
fn tried(port: u16, protocol: Transport) -> bool {
    (0..5).all(|n| {
        if n > 0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        bound(port, protocol)
    })
}

fn bound(port: u16, protocol: Transport) -> bool {
    let at = (doze_bind::LOOPBACK, port);
    let tcp = || any_in_use(port);
    let udp = || in_use(&UdpSocket::bind(at));
    match protocol {
        Transport::Tcp => tcp(),
        Transport::Udp => udp(),
        Transport::Both => tcp() || udp(),
    }
}

fn in_use<T>(bound: &std::io::Result<T>) -> bool {
    let e = bound.as_ref().err();
    e.is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
}

/// Some program listens at `port` of this address, or of every one. Linux says the second to whoever wants the port of one of
/// them; a Mac and Windows give it, and part the connections.
fn any_in_use(port: u16) -> bool {
    let mut all: Vec<SocketAddr> = vec![
        (doze_bind::LOOPBACK, port).into(),
        doze_bind::localhost::beside(port),
    ];
    if !cfg!(target_os = "linux") {
        all.push((Ipv4Addr::UNSPECIFIED, port).into());
        all.push((Ipv6Addr::UNSPECIFIED, port).into());
    }
    let bound = |at: SocketAddr| {
        let s = match at.is_ipv4() {
            true => tokio::net::TcpSocket::new_v4()?,
            false => tokio::net::TcpSocket::new_v6()?,
        };
        // As a listener would: a connection that ended a moment ago is in nobody's way. On Windows it means another thing.
        if cfg!(unix) {
            s.set_reuseaddr(true)?;
        }
        s.bind(at)
    };
    all.into_iter().any(|at| in_use(&bound(at)))
}

#[cfg(test)]
#[path = "moved_ports_tests.rs"]
mod tests;
