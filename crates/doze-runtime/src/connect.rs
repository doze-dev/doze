//! Happy Eyeballs v2 (RFC 8305) for the event loop: opening a TCP connection to a host with both IPv6 and IPv4
//! addresses so that a family the network silently drops costs a quarter of a second, not the request.
//!
//! Why: hosts behind Cloudflare and most CDNs publish AAAA and A records. On a network that black-holes IPv6 (the
//! owner's, 2026-11-28), tokio's `TcpStream::connect((host, port))` tries the addresses one after another, so the dead
//! IPv6 address takes the caller's whole timeout and IPv4 is never reached. doze-fetch races the families since #194;
//! this is the same rule for doze-aws's outbound calls (SNS https subscriptions, EventBridge API destinations, API
//! Gateway HTTP integrations, JWKS fetches, the Step Functions HTTP task).
//!
//! How (RFC 8305 sections 4 and 5, as `doze-fetch/src/http/eyeballs.rs`): the resolver's answer keeps the system's
//! order (getaddrinfo sorts it by RFC 6724, so a machine with working IPv6 prefers it); the addresses are interleaved
//! by family, starting with the family of the first; the first attempt starts at once and each next one
//! [`ATTEMPT_DELAY`] later, or as soon as an attempt fails. The first connection to open wins. The attempts are tasks
//! on the caller's runtime, not threads; the losers are aborted, so their sockets close, when the race returns or when
//! the caller's own timeout drops it. There is no deadline here: every caller already bounds the whole exchange.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::Instant;

/// How long one attempt has before the next starts beside it: RFC 8305's recommended Connection Attempt Delay.
pub const ATTEMPT_DELAY: Duration = Duration::from_millis(250);

/// Resolves `host` and opens a connection to `port` on the first of its addresses to answer (see the module).
///
/// # Errors
/// The name does not resolve, or no address accepted a connection; the error names each address and how it ended.
pub async fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await?.collect();
    race(&addrs, ATTEMPT_DELAY, TcpStream::connect).await
}

/// The order to try `addrs` in (RFC 8305 section 4): the families alternate, starting with the first address's,
/// each family keeping the system's order.
fn interleave(addrs: &[SocketAddr]) -> Vec<SocketAddr> {
    let first_v6 = addrs.first().is_some_and(SocketAddr::is_ipv6);
    let (first, second): (Vec<SocketAddr>, Vec<SocketAddr>) =
        addrs.iter().partition(|a| a.is_ipv6() == first_v6);
    let mut out = Vec::with_capacity(addrs.len());
    let (mut first, mut second) = (first.into_iter(), second.into_iter());
    loop {
        match (first.next(), second.next()) {
            (None, None) => return out,
            (a, b) => out.extend(a.into_iter().chain(b)),
        }
    }
}

fn family(addr: &SocketAddr) -> &'static str {
    if addr.is_ipv6() { "IPv6" } else { "IPv4" }
}

/// Races `dial` over `addrs`, starting one every `delay` (or at once after a failure); the first connection, or an
/// error naming every address tried and how it ended.
async fn race<D, F>(addrs: &[SocketAddr], delay: Duration, dial: D) -> io::Result<TcpStream>
where
    D: Fn(SocketAddr) -> F,
    F: Future<Output = io::Result<TcpStream>> + Send + 'static,
{
    let mut queue = interleave(addrs).into_iter();
    let mut next = queue.next();
    let mut attempts = JoinSet::new();
    let mut ended: Vec<String> = Vec::new();
    let mut next_at = Instant::now();
    loop {
        tokio::select! {
            biased;
            Some(done) = attempts.join_next(), if !attempts.is_empty() => match done {
                Ok((_, Ok(stream))) => return Ok(stream),
                Ok((addr, Err(e))) => {
                    ended.push(format!("{} {addr}: {e}", family(&addr)));
                    // RFC 8305 section 5: a failed attempt need not wait out the delay before the next begins.
                    next_at = Instant::now();
                }
                Err(e) => ended.push(e.to_string()),
            },
            () = tokio::time::sleep_until(next_at), if next.is_some() => {
                if let Some(addr) = next.take() {
                    let attempt = dial(addr);
                    attempts.spawn(async move { (addr, attempt.await) });
                    next = queue.next();
                    next_at = Instant::now() + delay;
                }
            },
            else => {
                let why = if ended.is_empty() { "no address to connect to".to_owned() } else { ended.join(", ") };
                return Err(io::Error::new(io::ErrorKind::ConnectionRefused, why));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn a(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    /// Stands in for a network: `[2001:db8::dead]` is black-holed (the attempt never ends, as a SYN to a dropped
    /// address does until the caller gives up), `[2001:db8::1]:P` is a working IPv6 path to the local listener on
    /// port P, and anything else is dialled for real (loopback only, in these tests). Documentation addresses
    /// (RFC 3849), so nothing here depends on the machine having IPv6.
    async fn net(addr: SocketAddr) -> io::Result<TcpStream> {
        match addr.ip().to_string().as_str() {
            "2001:db8::dead" => std::future::pending().await,
            "2001:db8::1" => TcpStream::connect(a(&format!("127.0.0.1:{}", addr.port()))).await,
            _ => TcpStream::connect(addr).await,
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

    /// The owner's network: IPv6 first in the system's order and black-holed for ever. Returning at all, connected
    /// to the IPv4 listener, is the proof; the 20 s bound only turns a hang into a failure (WHY generous: timing tests
    /// on loaded CI runners flake), far from the ~250 ms this takes.
    #[tokio::test]
    async fn a_black_holed_ipv6_falls_to_ipv4() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let v4 = l.local_addr().unwrap();
        let s = tokio::time::timeout(
            Duration::from_secs(20),
            race(&[a("[2001:db8::dead]:443"), v4], ATTEMPT_DELAY, net),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(s.peer_addr().unwrap(), v4);
    }

    /// IPv6 that answers is used: the delay is far beyond any loaded machine's connect time, so IPv4 never starts.
    #[tokio::test]
    async fn a_working_ipv6_is_used_when_it_answers_first() {
        let six = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let four = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let v6 = a(&format!(
            "[2001:db8::1]:{}",
            six.local_addr().unwrap().port()
        ));
        let s = race(
            &[v6, four.local_addr().unwrap()],
            Duration::from_secs(3600),
            net,
        )
        .await
        .unwrap();
        assert_eq!(s.peer_addr().unwrap(), six.local_addr().unwrap());
    }

    /// A refusal starts the next attempt at once: with an hour's delay, the IPv6 path is reached only if the
    /// refusal started it.
    #[tokio::test]
    async fn a_refusal_starts_the_next_attempt_at_once() {
        let closed = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap();
        let six = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let v6 = a(&format!(
            "[2001:db8::1]:{}",
            six.local_addr().unwrap().port()
        ));
        let s = tokio::time::timeout(
            Duration::from_secs(20),
            race(&[closed, v6], Duration::from_secs(3600), net),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(s.peer_addr().unwrap(), six.local_addr().unwrap());
    }

    /// Every address refused: the error names each, in the order tried.
    #[tokio::test]
    async fn every_refusal_is_named() {
        let one = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap();
        let two = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap();
        let e = race(&[one, two], Duration::from_millis(50), net)
            .await
            .err()
            .unwrap();
        let text = e.to_string();
        assert!(text.starts_with(&format!("IPv4 {one}: ")), "{text}");
        assert!(text.contains(&format!(", IPv4 {two}: ")), "{text}");
    }

    #[tokio::test]
    async fn nothing_to_try_says_so() {
        let e = race(&[], ATTEMPT_DELAY, net).await.err().unwrap();
        assert_eq!(e.to_string(), "no address to connect to");
    }

    /// The real entry point resolves a name: localhost reaches a loopback listener.
    #[tokio::test]
    async fn a_name_is_resolved_and_connected() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let s = connect("localhost", port).await;
        // localhost may resolve to ::1 first; with no listener there it is refused and 127.0.0.1 follows.
        assert_eq!(s.unwrap().peer_addr().unwrap().port(), port);
    }
}
