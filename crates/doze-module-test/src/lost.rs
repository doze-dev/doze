//! A boot that lost one of its ports. The harness probes a port free ([`crate::sandbox::free_port`]) and grants it;
//! the engine binds it later, after provision and plan, and another program can take it in that gap (doze-broker CI,
//! `module_boot`: "Address already in use" on 127.0.0.1:10295). No probe closes that gap for every program, and the
//! engine binds the port itself, in its own process, so there is no listener to hand over: a boot that lost a port is
//! made again on fresh ports, a bounded number of times, as the core's engine starts a process again on another port
//! (`doze_engine::ports::lost`).

use doze_module_proto::msg::instance::{Address, Granted};
use std::collections::BTreeMap;

/// How many times a boot is made before its failure is the answer.
pub(crate) const TRIES: usize = 3;

/// What an engine, or the system under it, says when the address it binds is held: the Unix wording (Rust's
/// `io::Error`, PostgreSQL, Valkey and MariaDB all quote it), and Windows' (WSAEADDRINUSE, os error 10048).
const IN_USE: [&str; 3] = [
    "address already in use",
    "os error 10048",
    "only one usage of each socket address",
];

/// The loopback TCP ports in an instance's `listeners`: each one's address, and its backend where that is TCP.
pub(crate) fn granted_ports(listeners: &BTreeMap<String, Granted>) -> Vec<u16> {
    let mut ports = Vec::new();
    for g in listeners.values() {
        ports.extend(port_of(&g.addr));
        if let Address::Tcp(a) = &g.backend {
            ports.extend(port_of(a));
        }
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

fn port_of(addr: &str) -> Option<u16> {
    addr.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
}

/// How an engine says it could not take an address, when it does not use the system's wording: doze-cloud's "cannot
/// listen on 127.0.0.1:11106: it is taken by aws-plugin (pid 8470)", which names the holder from `lsof`.
const COULD_NOT_TAKE: [&str; 5] = [
    "cannot listen",
    "could not listen",
    "taken by",
    "cannot bind",
    "failed to bind",
];

/// Whether a boot granted `ports` that failed with `message` lost one of them: the failure (the plan's log is quoted
/// in it) says an address was in use, or says it could not take one of the granted addresses, or one of the ports is
/// held now, when the instance's processes are stopped and the holder cannot be the instance. A boot granted no TCP
/// port has none to lose.
///
/// The second kind is there because the holder can be gone by the time this looks: doze-cloud's failure at
/// 127.0.0.1:11106 (a macOS CI run, 2026-12-17) named its holder, a program that had stopped when the port was probed
/// again, so nothing was held and the boot was not made again.
pub(crate) fn lost(message: &str, ports: &[u16]) -> bool {
    if ports.is_empty() {
        return false;
    }
    let said = message.to_lowercase();
    IN_USE.iter().any(|m| said.contains(m))
        || (COULD_NOT_TAKE.iter().any(|m| said.contains(m))
            && ports.iter().any(|&p| names(&said, p)))
        || ports.iter().any(|&p| held(p))
}

/// Whether `said` names `:port` as a whole number: `:1110` is not in `127.0.0.1:11106`.
fn names(said: &str, port: u16) -> bool {
    let tag = format!(":{port}");
    said.match_indices(&tag)
        .any(|(at, _)| !said[at + tag.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

fn held(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port))
        .is_err_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn granted(addr: &str, backend: Address) -> Granted {
        Granted {
            addr: addr.into(),
            url: format!("tcp://{addr}"),
            hosts: vec![],
            backend,
        }
    }

    #[test]
    fn the_granted_ports_are_the_addresses_and_the_tcp_backends() {
        let mut listeners = BTreeMap::new();
        listeners.insert(
            "main".into(),
            granted("127.0.0.1:10001", Address::Tcp("127.0.0.1:10002".into())),
        );
        listeners.insert(
            "side".into(),
            granted("127.0.0.1:10003", Address::Unix("/tmp/s.sock".into())),
        );
        assert_eq!(granted_ports(&listeners), [10001, 10002, 10003]);
    }

    #[test]
    fn a_failure_that_says_an_address_was_in_use_lost_a_port() {
        let free = crate::sandbox::free_port().unwrap();
        let unix = "echo not ready: exited during startup\necho-engine: Address already in use (os error 48)";
        assert!(lost(unix, &[free]));
        let windows =
            "bind: Only one usage of each socket address is normally permitted. (os error 10048)";
        assert!(lost(windows, &[free]));
        assert!(!lost(
            "echo not ready: exited during startup\nbad config",
            &[free]
        ));
        assert!(!lost(unix, &[]), "a boot with no TCP port has none to lose");
    }

    #[test]
    fn a_failure_that_names_a_granted_address_it_could_not_take_lost_it_though_its_holder_is_gone()
    {
        let free = crate::sandbox::free_port().unwrap();
        // Nothing holds `free` now: the program the message names has stopped since.
        let taken = format!(
            "local not ready: exited during startup\ndoze-cloud cannot listen on 127.0.0.1:{free}: it is taken by aws-plugin (pid 8470)."
        );
        assert!(lost(&taken, &[free]));
        assert!(lost(&taken, &[free.wrapping_add(7), free]));
    }

    #[test]
    fn a_failure_is_not_a_lost_port_without_a_granted_address_that_it_could_not_take() {
        let free = crate::sandbox::free_port().unwrap();
        let other = free.wrapping_add(7);
        let says = |what: &str| format!("not ready: exited during startup\n{what}");
        // The right words, another port.
        assert!(!lost(
            &says(&format!("cannot listen on 127.0.0.1:{other}: it is taken")),
            &[free]
        ));
        // The port as the front of a longer number is not the port.
        assert!(!lost(
            &says(&format!("cannot listen on 127.0.0.1:{free}0: it is taken")),
            &[free]
        ));
        // The granted address, but not a failure to take it.
        assert!(!lost(
            &says(&format!("connection refused by 127.0.0.1:{free}")),
            &[free]
        ));
    }

    #[test]
    fn a_port_held_by_another_program_after_the_failure_was_lost() {
        let free = crate::sandbox::free_port().unwrap();
        let taken = std::net::TcpListener::bind(("127.0.0.1", free)).unwrap();
        assert!(lost("echo not ready: exited during startup", &[free]));
        drop(taken);
        assert!(!lost("echo not ready: exited during startup", &[free]));
    }
}
