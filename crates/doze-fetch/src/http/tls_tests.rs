//! A whole GET through the in-process client, with the name lookup stubbed: what `doze modules verify` does against
//! registry.doze-dev.com, on networks where one family is broken. No real network: the stub answers for
//! `registry.test` and the dial stands in for the paths (see `net`).

#![allow(clippy::unwrap_used, clippy::panic)]

use super::super::{Budget, CONNECT, Failure, LIMIT};
use super::{Eyeballs, agent_with, request};
use doze_dial::ureq;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// The resolver's answer, fixed: as getaddrinfo would give it, in the system's order.
#[derive(Debug)]
struct Stub(Vec<SocketAddr>);

impl Resolver for Stub {
    fn resolve(
        &self,
        _: &Uri,
        _: &Config,
        _: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        for a in &self.0 {
            out.push(*a);
        }
        Ok(out)
    }
}

/// `[2001:db8::dead]` is black-holed (hangs until its time is up, as a dropped SYN does); `[2001:db8::1]:P` is a
/// working IPv6 path to the local listener on port P; the rest is dialled for real, on loopback. Documentation
/// addresses (RFC 3849), so the tests need no IPv6 on the machine running them.
fn net(addr: SocketAddr, within: Duration) -> io::Result<TcpStream> {
    match addr.ip().to_string().as_str() {
        "2001:db8::dead" => {
            std::thread::sleep(within);
            Err(io::ErrorKind::TimedOut.into())
        }
        "2001:db8::1" => {
            TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], addr.port())), within)
        }
        _ => TcpStream::connect_timeout(&addr, within),
    }
}

/// A local server answering every request with `body`; its port. Each family's listener says which it is, so a test
/// can tell from the body which path carried the request.
fn serve(body: &'static [u8]) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut req = [0u8; 2048];
            let _ = s.read(&mut req);
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(body);
        }
    });
    port
}

fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn get(
    addrs: Vec<SocketAddr>,
    port: u16,
    delay: Duration,
    budget: Budget,
) -> Result<Vec<u8>, Failure> {
    let agent = agent_with(
        Eyeballs {
            delay,
            dial: net,
            ..Eyeballs::new(CONNECT)
        },
        Stub(addrs),
    );
    request(
        &agent,
        &format!("http://registry.test:{port}/index.yaml"),
        budget,
        LIMIT,
    )
}

fn v6(port: u16, host: &str) -> SocketAddr {
    format!("[2001:db8::{host}]:{port}").parse().unwrap()
}

fn v4(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// The owner's network, 2026-11-28: AAAA first and black-holed, A working. The fetch succeeds over IPv4. Budget
/// 10 s so load cannot fail it; the 5 s bound is what proves the race: ureq's one-after-another connector would
/// give the two dead AAAA 5.3 s and 2.7 s of it before trying IPv4 (about 8 s), the race starts IPv4 at 250 ms. 5 s
/// is twenty times what it takes unloaded, generous on purpose: timing tests on loaded runners flaked all week.
#[test]
fn a_black_holed_ipv6_is_passed_over_for_ipv4() {
    let port = serve(b"four");
    let budget = Budget::of(Duration::from_secs(10));
    let start = Instant::now();
    let got = get(
        vec![v6(port, "dead"), v6(port, "dead"), v4(port), v4(port)],
        port,
        doze_dial::ATTEMPT_DELAY,
        budget,
    );
    assert_eq!(got.unwrap(), b"four");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
}

/// IPv6 that works is used: the attempt delay is far longer than any connect to loopback, so IPv4 never starts.
#[test]
fn a_working_ipv6_carries_the_request() {
    let six = serve(b"six");
    let four = serve(b"four");
    let got = get(
        vec![v6(six, "1"), v4(four)],
        six,
        Duration::from_secs(30),
        Budget::of(Duration::from_secs(60)),
    );
    assert_eq!(got.unwrap(), b"six");
}

/// Both families down: one line naming each address and how it ended, as `registry.doze-dev.com: …` will show.
/// 5 s: Windows takes 1-2 s to report a refused loopback connect (it retries the SYN after the reset).
#[test]
fn both_families_down_say_what_was_tried() {
    let port = closed_port();
    let got = get(
        vec![v6(port, "dead"), v4(port)],
        port,
        Duration::from_millis(50),
        Budget::of(Duration::from_secs(5)),
    );
    let Err(Failure::Unreachable(why)) = got else {
        panic!("{got:?}")
    };
    assert_eq!(
        why,
        format!("IPv6 [2001:db8::dead]:{port} did not answer, IPv4 127.0.0.1:{port} refused")
    );
}

/// A race to a CONNECT proxy that fails says it was the proxy, not the registry, that could not be reached.
#[test]
fn a_proxy_that_cannot_be_reached_is_named() {
    let tried = doze_dial::Tried(vec![(v4(3128), doze_dial::Ended::Refused)]);
    let e = |host: &str| {
        ureq::Error::Io(io::Error::other(super::Raced {
            host: host.into(),
            tried: tried.clone(),
        }))
    };
    let url = "https://registry.doze-dev.com/index.yaml";
    assert_eq!(
        super::raced(&e("registry.doze-dev.com"), url).unwrap(),
        "IPv4 127.0.0.1:3128 refused"
    );
    assert_eq!(
        super::raced(&e("proxy.corp"), url).unwrap(),
        "the proxy proxy.corp could not be reached: IPv4 127.0.0.1:3128 refused"
    );
    assert_eq!(super::raced(&ureq::Error::HostNotFound, url), None);
}
