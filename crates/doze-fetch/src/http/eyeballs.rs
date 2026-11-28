//! Happy Eyeballs v2 (RFC 8305): opening a connection to a host with both IPv6 and IPv4 addresses so that a family
//! the network silently drops costs a quarter of a second, not the request.
//!
//! Why: registry.doze-dev.com sits behind Cloudflare, which publishes two AAAA and two A records. On a network that
//! black-holes IPv6 (the owner's Mac, 2026-11-28: `curl -6` had no answer in 5 s, `curl -4` the index in about a
//! second), ureq's own connector tried the addresses one after another, giving the first AAAA half the 3 s budget and
//! the second a quarter, so IPv4 got what was left: `doze modules verify` failed 6 runs in 11, every run taking the
//! whole 3 s. Browsers, curl and Go's dialer race the families instead, and so does this.
//!
//! How (RFC 8305 sections 4 and 5): the resolver's answer keeps the system's order (getaddrinfo sorts it by RFC 6724,
//! so a machine with working IPv6 prefers it); the addresses are interleaved by family, starting with the family of
//! the first; the first attempt starts at once and each next one [`ATTEMPT_DELAY`] later, or as soon as an attempt
//! fails. The first connection to open wins; the others are left to end on their own and their sockets are closed,
//! unread. Every attempt is bounded by the one deadline, so the whole race never outlasts the connect budget.
//!
//! Not covered: the separate A and AAAA queries of RFC 8305 section 3 (getaddrinfo answers once, with both), and a
//! path that connects and then drops large packets (an MTU black hole), which only the request's own timeout catches.
//!
//! Built in both clients, so its tests run in every build; only the in-process one (`tls`) dials with it (curl races
//! the families itself).

use std::fmt;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long one attempt has before the next starts beside it: RFC 8305's recommended Connection Attempt Delay.
pub(super) const ATTEMPT_DELAY: Duration = Duration::from_millis(250);

/// Opens one connection to an address within a time; the tests swap it for one that stands in for a network.
pub(super) type Dial = fn(SocketAddr, Duration) -> io::Result<TcpStream>;

/// The real dial.
pub(super) fn dial(addr: SocketAddr, within: Duration) -> io::Result<TcpStream> {
    TcpStream::connect_timeout(&addr, within)
}

/// Every address tried, in the order tried, and how each ended: what a person reads when none connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Tried(pub(super) Vec<(SocketAddr, Ended)>);

/// How one attempt ended, short of connecting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ended {
    /// Nothing came back before the deadline (the packets were dropped).
    Silent,
    /// The host said no.
    Refused,
    /// This machine has no route to it (no IPv6 here, say).
    NoRoute,
    /// Anything else, as the system said it.
    Failed(String),
}

impl Ended {
    fn of(e: &io::Error) -> Ended {
        use io::ErrorKind as K;
        match e.kind() {
            K::TimedOut | K::WouldBlock => Ended::Silent,
            K::ConnectionRefused => Ended::Refused,
            K::HostUnreachable | K::NetworkUnreachable | K::NetworkDown | K::AddrNotAvailable => {
                Ended::NoRoute
            }
            _ => Ended::Failed(e.to_string()),
        }
    }
}

impl fmt::Display for Tried {
    /// `IPv6 [2606:4700::6815:14f0]:443 did not answer, IPv4 104.21.20.240:443 refused`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("no address to connect to");
        }
        for (i, (addr, ended)) in self.0.iter().enumerate() {
            let family = if addr.is_ipv6() { "IPv6" } else { "IPv4" };
            let how = match ended {
                Ended::Silent => "did not answer",
                Ended::Refused => "refused",
                Ended::NoRoute => "has no route from here",
                Ended::Failed(why) => why,
            };
            let sep = if i == 0 { "" } else { ", " };
            write!(f, "{sep}{family} {addr} {how}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Tried {}

/// The order to try `addrs` in (RFC 8305 section 4): the families alternate, starting with the first address's,
/// each family keeping the system's order.
pub(super) fn interleave(addrs: &[SocketAddr]) -> Vec<SocketAddr> {
    let first_v6 = addrs.first().is_some_and(SocketAddr::is_ipv6);
    let (mut first, mut second): (Vec<SocketAddr>, Vec<SocketAddr>) =
        addrs.iter().partition(|a| a.is_ipv6() == first_v6);
    let mut out = Vec::with_capacity(addrs.len());
    first.reverse();
    second.reverse();
    while !first.is_empty() || !second.is_empty() {
        out.extend(first.pop());
        out.extend(second.pop());
    }
    out
}

/// Races connections to `addrs` (see the module), starting one every `delay`, all done by `within`; the first to
/// open, or every address and how it ended.
pub(super) fn race(
    addrs: &[SocketAddr],
    within: Duration,
    delay: Duration,
    dial: Dial,
) -> Result<TcpStream, Tried> {
    let deadline = Instant::now() + within;
    let mut queue = interleave(addrs);
    queue.reverse();
    let (tx, rx) = mpsc::channel::<(usize, io::Result<TcpStream>)>();
    let mut tried: Vec<(SocketAddr, Option<Ended>)> = Vec::with_capacity(queue.len());
    let mut next_at = Instant::now();
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        if now >= next_at
            && let Some(addr) = queue.pop()
        {
            let i = tried.len();
            tried.push((addr, None));
            start(
                addr,
                deadline.saturating_duration_since(now),
                dial,
                i,
                tx.clone(),
            );
            next_at = now + delay;
        }
        let running = tried.iter().any(|(_, e)| e.is_none());
        if !running && queue.is_empty() {
            break;
        }
        let wake = if queue.is_empty() {
            deadline
        } else {
            next_at.min(deadline)
        };
        match rx.recv_timeout(wake.saturating_duration_since(Instant::now())) {
            Ok((_, Ok(stream))) => return Ok(stream),
            Ok((i, Err(e))) => {
                note(&mut tried, i, &e);
                // RFC 8305 section 5: a failed attempt need not wait out the delay before the next begins.
                next_at = Instant::now();
            }
            Err(_) => {}
        }
    }
    // What landed as time ran out: a connection still counts, and a failure is said as what it was.
    while let Ok((i, got)) = rx.try_recv() {
        match got {
            Ok(stream) => return Ok(stream),
            Err(e) => note(&mut tried, i, &e),
        }
    }
    Err(Tried(
        tried
            .into_iter()
            .map(|(a, e)| (a, e.unwrap_or(Ended::Silent)))
            .collect(),
    ))
}

/// Records how attempt `i` ended.
fn note(tried: &mut [(SocketAddr, Option<Ended>)], i: usize, e: &io::Error) {
    if let Some((_, ended)) = tried.get_mut(i) {
        *ended = Some(Ended::of(e));
    }
}

/// Starts one attempt on its own thread; it reports to `tx`, which is gone once the race is decided, and so a late
/// connection is dropped (closed) the moment it opens.
fn start(
    addr: SocketAddr,
    within: Duration,
    dial: Dial,
    i: usize,
    tx: mpsc::Sender<(usize, io::Result<TcpStream>)>,
) {
    let report = tx.clone();
    let spawned = std::thread::Builder::new()
        .name("doze-connect".into())
        .spawn(move || {
            let _ = tx.send((i, dial(addr, within)));
        });
    if let Err(e) = spawned {
        let _ = report.send((i, Err(e)));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn a(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    /// Stands in for a network: `[2001:db8::dead]` is black-holed (the attempt hangs until its time is up, as a SYN
    /// to a dropped address does), `[2001:db8::1]:P` is a working IPv6 path to the local listener on port P, and
    /// anything else is dialled for real (loopback only, in these tests). Documentation addresses (RFC 3849), so
    /// nothing here depends on the machine having IPv6 at all.
    fn net(addr: SocketAddr, within: Duration) -> io::Result<TcpStream> {
        match addr.ip().to_string().as_str() {
            "2001:db8::dead" => {
                std::thread::sleep(within);
                Err(io::ErrorKind::TimedOut.into())
            }
            "2001:db8::1" => dial(a(&format!("127.0.0.1:{}", addr.port())), within),
            _ => dial(addr, within),
        }
    }

    #[test]
    fn families_alternate_starting_with_the_systems_first_choice() {
        let six = [a("[2001:db8::1]:1"), a("[2001:db8::2]:1")];
        let four = [a("192.0.2.1:1"), a("192.0.2.2:1"), a("192.0.2.3:1")];
        assert_eq!(
            interleave(&[six[0], six[1], four[0], four[1], four[2]]),
            vec![six[0], four[0], six[1], four[1], four[2]]
        );
        assert_eq!(
            interleave(&[four[0], four[1], six[0]]),
            vec![four[0], six[0], four[1]]
        );
        assert!(interleave(&[]).is_empty());
    }

    /// The owner's network: IPv6 first in the system's order and black-holed. IPv4 starts after the delay and wins.
    /// The black hole hangs for the whole 30 s budget, so returning at all, via the IPv4 listener, is the proof; the
    /// 20 s bound is only there to fail rather than hang, far from the ~250 ms this takes unloaded (WHY generous:
    /// timing tests on loaded CI runners have flaked all week).
    #[test]
    fn a_black_holed_ipv6_falls_to_ipv4_well_inside_the_budget() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let v4 = l.local_addr().unwrap();
        let start = Instant::now();
        let s = race(
            &[a("[2001:db8::dead]:443"), v4],
            Duration::from_secs(30),
            ATTEMPT_DELAY,
            net,
        )
        .unwrap();
        assert_eq!(s.peer_addr().unwrap(), v4);
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{:?}",
            start.elapsed()
        );
    }

    /// IPv6 that answers is used: the delay is set far beyond any loaded machine's connect time, so IPv4 never
    /// starts and the IPv6 path's listener is the one connected.
    #[test]
    fn a_working_ipv6_is_used_when_it_answers_first() {
        let six = TcpListener::bind("127.0.0.1:0").unwrap();
        let four = TcpListener::bind("127.0.0.1:0").unwrap();
        let v6 = a(&format!(
            "[2001:db8::1]:{}",
            six.local_addr().unwrap().port()
        ));
        let s = race(
            &[v6, four.local_addr().unwrap()],
            Duration::from_secs(60),
            Duration::from_secs(30),
            net,
        )
        .unwrap();
        assert_eq!(s.peer_addr().unwrap(), six.local_addr().unwrap());
    }

    /// An address that fails does not hold the next back for the delay: the budget (10 s) is shorter than the delay
    /// (30 s), so the IPv6 path can only be tried at all if the refusal started it. (Windows takes 1-2 s to report a
    /// refused loopback connect, well inside 10 s.)
    #[test]
    fn a_refusal_starts_the_next_attempt_at_once() {
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let six = TcpListener::bind("127.0.0.1:0").unwrap();
        let v6 = a(&format!(
            "[2001:db8::1]:{}",
            six.local_addr().unwrap().port()
        ));
        let s = race(
            &[closed, v6],
            Duration::from_secs(10),
            Duration::from_secs(30),
            net,
        )
        .unwrap();
        assert_eq!(s.peer_addr().unwrap(), six.local_addr().unwrap());
    }

    /// Both families down: the error names each address and how it ended, in the order tried. 5 s, not less: Windows
    /// retries a SYN that met a reset and takes 1-2 s to say "refused", which a shorter budget would read as silence.
    #[test]
    fn both_families_down_names_every_attempt() {
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let Err(tried) = race(
            &[a("[2001:db8::dead]:443"), closed],
            Duration::from_secs(5),
            Duration::from_millis(50),
            net,
        ) else {
            panic!("connected to nothing")
        };
        assert_eq!(
            tried.to_string(),
            format!("IPv6 [2001:db8::dead]:443 did not answer, IPv4 {closed} refused")
        );
    }

    #[test]
    fn nothing_to_try_says_so() {
        let got = race(&[], Duration::from_secs(1), ATTEMPT_DELAY, net);
        assert_eq!(got.err().unwrap().to_string(), "no address to connect to");
    }
}
