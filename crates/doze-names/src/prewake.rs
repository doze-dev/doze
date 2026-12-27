//! Waking a name's service at its lookup (docs/port/names/PLAN.md, "Who uses names"; doze-containers
//! INTEGRATION-PLAN W10). A connection to a sleeping container wakes it, and its VM with it; told at the lookup
//! instead, the VM boots while the client is still between its answer and its connection, which is most of a cold
//! start's wait when the client is a browser.
//!
//! The name's entry carries the socket ([`crate::registry::Entry::wake`]); whoever answers the lookup (the network
//! daemon, or the doze program holding the resolver) connects and sends one line, the containers control protocol's
//! hello as client `dns`, which that engine takes as "wake early", and hangs up. The answer is never held for it:
//! the line goes from a thread of its own, at most once per socket every [`EVERY`], and a socket that refuses costs
//! nothing (the connection still wakes what it reaches).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The containers control protocol this hello speaks (`doze_containers_proto::CONTROL_PROTO`; a test there holds
/// the two equal). An engine of another protocol refuses the hello, and only the early wake is lost.
pub const CONTROL_PROTO: u32 = 1;

/// The client name that asks an engine to wake early, and no more.
pub const CLIENT: &str = "dns";

/// A browser asks a name several times a second (A, AAAA, HTTPS records, each tab): one poke stands for them all.
pub const EVERY: Duration = Duration::from_secs(2);

static LAST: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// The line sent: `{"hello":{"proto":1,"client":"dns"}}`.
pub fn hello_line() -> String {
    format!("{{\"hello\":{{\"proto\":{CONTROL_PROTO},\"client\":\"{CLIENT}\"}}}}\n")
}

/// Whether `socket` was not poked in the last [`EVERY`]; records this one.
fn due(socket: &str, now: Instant) -> bool {
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let seen = last.get_or_insert_with(HashMap::new);
    seen.retain(|_, at| now.duration_since(*at) < EVERY);
    if seen.contains_key(socket) {
        return false;
    }
    seen.insert(socket.to_string(), now);
    true
}

/// Tells the service behind `socket` that its name was looked up, from a thread of its own; returns at once.
pub fn poke(socket: &str) {
    if !due(socket, Instant::now()) {
        return;
    }
    let socket = socket.to_string();
    let _ = std::thread::Builder::new()
        .name("doze-names-prewake".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let _ = send(&socket);
        });
}

#[cfg(unix)]
fn send(socket: &str) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let mut s = doze_os::local::LocalStream::connect(socket.as_ref())?;
    s.set_write_timeout(Some(Duration::from_secs(1)))?;
    s.set_read_timeout(Some(Duration::from_secs(1)))?;
    s.write_all(hello_line().as_bytes())?;
    s.shutdown(std::net::Shutdown::Write)?;
    // Its hello back, or its end: the line was read before it hung up.
    let mut buf = [0u8; 256];
    let _ = s.read(&mut buf);
    Ok(())
}

/// No socket to wake on Windows: names for containers are macOS only.
#[cfg(not(unix))]
fn send(_socket: &str) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn one_poke_per_socket_per_interval() {
        let t = Instant::now();
        assert!(due("/tmp/a.sock", t));
        assert!(!due("/tmp/a.sock", t + Duration::from_millis(500)));
        assert!(due("/tmp/b.sock", t));
        assert!(due("/tmp/a.sock", t + EVERY + Duration::from_millis(1)));
    }

    #[test]
    fn the_hello_is_the_control_protocols_first_line() {
        assert_eq!(CONTROL_PROTO, doze_containers_proto::CONTROL_PROTO);
        let g: doze_containers_proto::control::Greeting =
            serde_json::from_str(hello_line().trim_end()).unwrap();
        assert_eq!(
            g,
            doze_containers_proto::control::Greeting::client(CLIENT, "")
        );
    }

    #[cfg(all(unix, feature = "serve"))]
    #[test]
    fn a_lookup_of_a_name_with_a_wake_socket_sends_the_hello_there() {
        let dir = crate::registry::tests::home();
        let sock = dir.join("engine.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let reg = crate::Registry::open(&dir, "test");
        let lease = reg
            .claim_at(
                &crate::Name::qualified("web", "containers"),
                std::net::Ipv4Addr::LOCALHOST,
            )
            .unwrap();
        lease.wake_by(&sock.to_string_lossy()).unwrap();
        let cfg = crate::resolver::ResolverConfig::from_registry(&reg);
        assert_eq!(
            (cfg.resolve)("web.containers.doze"),
            Some(std::net::Ipv4Addr::LOCALHOST)
        );
        let (mut conn, _) = listener.accept().unwrap();
        let mut got = String::new();
        std::io::Read::read_to_string(&mut conn, &mut got).unwrap();
        assert_eq!(got, hello_line());
    }
}
