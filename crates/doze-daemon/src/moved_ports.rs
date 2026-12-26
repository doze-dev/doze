//! The ports that the running daemon gave the blocks of a stack without names instead of their own (doze-config's
//! `spread`), on record in its run folder. They were free when it started and are its own now, so whoever reads doze.hcl
//! while it runs goes by the record and not by what is free.
//!
//! | The record                      | Whoever reads doze.hcl                                        |
//! |---------------------------------|---------------------------------------------------------------|
//! | is a living daemon's            | takes its ports, and looks for a free one for any other block |
//! | is there no more, or a dead one's | looks for free ones                                         |
//! | is missing, and a daemon runs   | takes the first by number, as that older daemon did           |

use crate::ctl::{self, RunDir};
use doze_config::host::PortsHere;
use doze_config::model::Transport;
use doze_order::Keyed;
use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};

fn file(run: &RunDir) -> PathBuf {
    run.path().join("ports.given")
}

/// Writes down what `cfg` has this process give: a line that says who it is, then `<port> <key>` each.
///
/// # Errors
/// It cannot be written.
pub(crate) fn record(run: &RunDir, cfg: &doze_config::Config) -> std::io::Result<()> {
    if cfg.moved_ports.is_empty() {
        gone(run);
        return Ok(());
    }
    let pid = std::process::id();
    let mark = doze_os::identity::mark(pid).unwrap_or_default();
    let mut text = format!("{pid} {mark}\n");
    for (key, port) in &cfg.moved_ports {
        text.push_str(&format!("{port} {key}\n"));
    }
    std::fs::write(file(run), text)
}

pub(crate) fn gone(run: &RunDir) {
    let _ = std::fs::remove_file(file(run));
}

/// The ports here, for the stack whose state is in `data_dir`.
#[must_use]
pub fn here(data_dir: &Path) -> PortsHere {
    let run = RunDir::of(data_dir);
    let text = std::fs::read_to_string(file(&run)).unwrap_or_default();
    let mut lines = text.lines();
    if lines.next().is_some_and(is_there) {
        let one = |l: &str| {
            let (port, key) = l.split_once(' ')?;
            Some((key.to_owned(), port.parse().ok()?))
        };
        return PortsHere {
            given: lines.filter_map(one).keyed(),
            look: true,
        };
    }
    PortsHere {
        look: ctl::pid(&run).is_none(),
        ..PortsHere::default()
    }
}

/// Whether the process `who` names (`<pid> <mark>`) is there still.
fn is_there(who: &str) -> bool {
    let (pid, mark) = who.split_once(' ').unwrap_or((who, ""));
    let Ok(pid) = pid.parse() else { return false };
    let same = |now: String| mark.is_empty() || now == mark;
    doze_os::process::alive(pid) && doze_os::identity::mark(pid).is_none_or(same)
}

/// Whether some program listens at `port` of 127.0.0.1.
#[must_use]
pub fn someone_has(port: u16, protocol: Transport) -> bool {
    let at = (doze_bind::LOOPBACK, port);
    let tcp = || TcpListener::bind(at).err();
    let udp = || UdpSocket::bind(at).err();
    let taken = match protocol {
        Transport::Tcp => tcp(),
        Transport::Udp => udp(),
        Transport::Both => tcp().or_else(udp),
    };
    taken.is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
}

#[cfg(test)]
#[path = "moved_ports_tests.rs"]
mod tests;
