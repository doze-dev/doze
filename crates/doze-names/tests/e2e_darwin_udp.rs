//! UDP through the macOS network daemon end to end (docs/port/names/reachability.md, "netd: stateless UDP
//! translation"): real tunnel, real route, real datagrams.
//!
//! Skipped unless `DOZE_NAMES_E2E=foreground`, which `scripts/names-e2e-darwin.sh` sets after starting `doze-netd` as
//! root for a private `DOZE_HOME`. It never runs against ~/.doze.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use doze_names::{Name, Net, Registry};
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn e2e() -> Option<Registry> {
    if std::env::var("DOZE_NAMES_E2E").as_deref() != Ok("foreground") {
        eprintln!(
            "skipped: run scripts/names-e2e-darwin.sh (it starts the daemon for a private home)"
        );
        return None;
    }
    let net = Net::native();
    assert!(net.virtual_, "the translating daemon exists on macOS only");
    assert!(
        TcpListener::bind((net.gateway(), 0)).is_ok(),
        "the daemon's interface ({}) is not up",
        net.gateway()
    );
    let home =
        PathBuf::from(std::env::var("DOZE_HOME").expect("the script sets a private DOZE_HOME"));
    Some(Registry::open(&home, "e2e"))
}

/// A UDP socket whose send and receive buffers hold a 65,507-byte datagram (macOS sends at most 9,216 by default).
fn big(s: UdpSocket) -> UdpSocket {
    let s = socket2::Socket::from(s);
    s.set_send_buffer_size(256 * 1024).unwrap();
    s.set_recv_buffer_size(256 * 1024).unwrap();
    s.into()
}

fn echo(s: UdpSocket) {
    let s = big(s);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 65_535];
        while let Ok((n, from)) = s.recv_from(&mut buf) {
            let _ = s.send_to(&buf[..n], from);
        }
    });
}

/// A client connected to `addr`; what came back for `payload`, or the error.
fn ask(addr: SocketAddr, payload: &[u8]) -> std::io::Result<Vec<u8>> {
    let c = big(UdpSocket::bind("0.0.0.0:0")?);
    c.connect(addr)?;
    c.set_read_timeout(Some(Duration::from_secs(3)))?;
    c.send(payload)?;
    let mut buf = vec![0u8; 65_535];
    let n = c.recv(&mut buf)?;
    Ok(buf[..n].to_vec())
}

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

#[test]
fn a_datagram_to_a_name_is_echoed_and_tcp_on_the_same_port_is_apart() {
    let Some(r) = e2e() else { return };
    let lease = r.claim(&Name::qualified("dns", "udp")).unwrap();
    let (socket, _udp) = lease.listen_udp(53).unwrap().into_parts();
    echo(socket);
    let (tcp, _tcp) = lease.listen(53).unwrap().into_parts();
    let addr = SocketAddr::from((lease.ip, 53));
    for size in [0, 1, 512, 1400] {
        assert_eq!(
            ask(addr, &bytes(size)).unwrap(),
            bytes(size),
            "{size} bytes"
        );
    }
    // TCP on the same number reaches the TCP listener, not the UDP one.
    let _c = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3)).unwrap();
    tcp.set_nonblocking(false).unwrap();
    assert!(tcp.accept().is_ok());
}

/// Larger than the tunnel's 16,384-byte MTU: the Mac fragments it, the daemon passes each fragment, and both
/// kernels reassemble.
#[test]
fn a_60000_byte_datagram_goes_through_fragmented() {
    let Some(r) = e2e() else { return };
    let lease = r.claim(&Name::qualified("syslog", "udp")).unwrap();
    let (socket, _fwd) = lease.listen_udp(514).unwrap().into_parts();
    echo(socket);
    let payload = bytes(60_000);
    let got = ask(SocketAddr::from((lease.ip, 514)), &payload).unwrap();
    assert_eq!(got.len(), payload.len());
    assert!(got == payload, "the datagram came back changed");
}

/// What 127.0.0.1 does for a closed UDP port, a name does too: a connected socket fails at once.
#[test]
fn a_udp_port_nobody_registered_is_refused_at_once() {
    let Some(r) = e2e() else { return };
    let lease = r.claim(&Name::qualified("sink", "refused")).unwrap();
    let start = Instant::now();
    let err = ask(SocketAddr::from((lease.ip, 8125)), b"metric:1|c").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ConnectionRefused, "{err}");
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "took {:?}",
        start.elapsed()
    );
}

/// The service's socket is gone but its port is still registered: this machine's own unreachable comes back through
/// the daemon, turned round, so the client fails at once here too.
#[test]
fn a_registered_port_whose_service_is_gone_is_refused_through_the_kernels_error() {
    let Some(r) = e2e() else { return };
    let lease = r.claim(&Name::qualified("sink", "gone")).unwrap();
    let private = {
        let s = UdpSocket::bind((Net::native().gateway(), 0)).unwrap();
        s.local_addr().unwrap().port()
    };
    lease.forward_udp(8125, private).unwrap();
    let start = Instant::now();
    let err = ask(SocketAddr::from((lease.ip, 8125)), b"metric:1|c").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::ConnectionRefused, "{err}");
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "took {:?}",
        start.elapsed()
    );
    lease.unforward_udp(8125).unwrap();
}
