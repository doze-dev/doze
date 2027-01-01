//! The in-process client (feature `tls`): `ureq` over `rustls` with `ring`, certificates checked against this machine's
//! own trust store (the keychain, /etc/ssl, the Windows store), so a proxy a company trusts is trusted here too. Not a
//! bundled root list: `webpki-roots` is CDLA-Permissive-2.0, outside the licences deny.toml allows.
//!
//! Connections open by racing the host's IPv6 and IPv4 addresses (the doze-dial crate, which also holds
//! ureq's version: `doze_dial::ureq`), in place of ureq's own TCP connector, which tries them one after another and let
//! a black-holed IPv6 spend the registry's whole budget. What is here is doze-fetch's own: its agent (the trust store,
//! the user agent), its budgets and its words for each way a request fails.

use super::{
    Budget, CONNECT, Comes, Failure, TOO_BIG, UNTRUSTED, dns_failure, gone_silent, no_connection,
    timed_out,
};
use doze_dial::ureq;
use doze_dial::{Eyeballs, Raced};
use std::io::Read as _;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, Resolver};

pub(super) fn get(url: &str, budget: Budget, limit: u64) -> Result<Vec<u8>, Failure> {
    request(agent(), url, budget, limit)
}

fn request(agent: &ureq::Agent, url: &str, budget: Budget, limit: u64) -> Result<Vec<u8>, Failure> {
    let timeout = budget.whole;
    let mut resp = agent
        .get(url)
        .config()
        .timeout_global(Some(timeout))
        // The whole race's: every address's attempt ends by it (doze-dial).
        .timeout_connect(Some(budget.connect))
        .build()
        .call()
        .map_err(|e| Failure::Unreachable(raced(&e, url).unwrap_or_else(|| words(&e, budget))))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(Failure::Status(status));
    }
    resp.body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| Failure::Unreachable(words(&e, budget)))
}

/// An archive: it may take as long as something of it comes. A thread of its own reads it, for a read cannot be given a
/// limit; one that is given up is left to end with this program, which goes on only to say so.
pub(super) fn archive<S: Fn(&str)>(
    url: &str,
    silent: Duration,
    limit: u64,
    comes: &mut Comes<S>,
) -> Result<Vec<u8>, Failure> {
    let budget = Budget {
        whole: silent,
        connect: silent.min(CONNECT),
    };
    let resp = agent()
        .get(url)
        .config()
        .timeout_resolve(Some(silent))
        .timeout_connect(Some(budget.connect))
        .timeout_recv_response(Some(silent))
        .build()
        .call()
        .map_err(|e| Failure::Unreachable(raced(&e, url).unwrap_or_else(|| words(&e, budget))))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(Failure::Status(status));
    }
    let all = resp.body().content_length();
    if all.is_some_and(|all| all > limit) {
        return Err(Failure::Unreachable(TOO_BIG.into()));
    }
    let (tx, rx) = std::sync::mpsc::sync_channel::<std::io::Result<Vec<u8>>>(16);
    let mut body = resp.into_body().into_reader();
    let reads = std::thread::Builder::new().name("doze-download".into());
    let reads = reads.spawn(move || {
        loop {
            let mut some = vec![0; 64 << 10];
            let read = body.read(&mut some);
            let last = !matches!(read, Ok(1..));
            let sent = tx.send(read.map(|n| {
                some.truncate(n);
                some
            }));
            if last || sent.is_err() {
                return;
            }
        }
    });
    reads.map_err(|e| Failure::Unreachable(format!("no thread to read it with ({e})")))?;
    gathered(&rx, (silent, limit), all, comes)
}

/// What the reader sends, put together. An empty piece is the end.
fn gathered<S: Fn(&str)>(
    rx: &Receiver<std::io::Result<Vec<u8>>>,
    (silent, limit): (Duration, u64),
    all: Option<u64>,
    comes: &mut Comes<S>,
) -> Result<Vec<u8>, Failure> {
    let mut got = Vec::new();
    let mut last = Instant::now();
    let look = (silent / 5).min(Duration::from_secs(1));
    let failed = |why: String| Err(Failure::Unreachable(why));
    loop {
        match rx.recv_timeout(look) {
            Ok(Ok(some)) if some.is_empty() => return Ok(got),
            Ok(Ok(some)) => {
                last = Instant::now();
                got.extend_from_slice(&some);
                if got.len() as u64 > limit {
                    return failed(TOO_BIG.into());
                }
            }
            Ok(Err(e)) => return failed(format!("the connection failed ({e})")),
            Err(RecvTimeoutError::Timeout) if last.elapsed() >= silent => {
                return failed(gone_silent(silent));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return failed("the connection failed".into()),
        }
        comes.at(got.len(), all, last.elapsed());
    }
}

fn words(e: &ureq::Error, budget: Budget) -> String {
    let timeout = budget.whole;
    match e {
        ureq::Error::HostNotFound => "no DNS answer".into(),
        ureq::Error::Timeout(ureq::Timeout::Connect) => no_connection(budget.connect),
        ureq::Error::Timeout(_) => timed_out(timeout),
        ureq::Error::ConnectionFailed => "the connection was refused".into(),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => timed_out(timeout),
        // A failed name lookup reaches here as an uncategorised I/O error carrying getaddrinfo's words.
        ureq::Error::Io(io) if dns_failure(&io.to_string()) => "no DNS answer".into(),
        ureq::Error::Io(io) => format!("the connection failed ({io})"),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => UNTRUSTED.into(),
        ureq::Error::BodyExceedsLimit(_) => TOO_BIG.into(),
        ureq::Error::ConnectProxyFailed(why) => format!("the proxy refused the connection ({why})"),
        // ureq's error is non-exhaustive: anything else is said as it is, with what failed.
        other => format!("the request failed ({other})"),
    }
}

/// The race's account, when `e` is one: every address and how each ended, naming the proxy when it was the proxy
/// that could not be reached.
fn raced(e: &ureq::Error, url: &str) -> Option<String> {
    let r = Raced::of(e)?;
    // ureq parses URLs already, so parsing this one again adds no code (a hand split measured 336 B more).
    let wanted = url.parse::<ureq::http::Uri>().ok();
    if wanted.as_ref().and_then(|u| u.host()) == Some(r.host.as_str()) {
        Some(r.tried.to_string())
    } else {
        Some(format!(
            "the proxy {} could not be reached: {}",
            r.host, r.tried
        ))
    }
}

/// One agent for the run, built on first use: loading the trust store is the slow part, and only a command that goes
/// out pays for it.
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| agent_with(Eyeballs::new(CONNECT), DefaultResolver::default()))
}

/// An agent dialling with `eyeballs` and looking names up with `resolver` (the system's, but for the tests' stub).
fn agent_with(eyeballs: Eyeballs, resolver: impl Resolver) -> ureq::Agent {
    let roots: Vec<Certificate<'static>> = rustls_native_certs::load_native_certs()
        .certs
        .iter()
        .map(|c| Certificate::from_der(c.as_ref()).to_owned())
        .collect();
    let tls = TlsConfig::builder()
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .root_certs(RootCerts::new_with_certs(&roots))
        .build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .user_agent(concat!("doze/", env!("CARGO_PKG_VERSION")))
        .build();
    ureq::Agent::with_parts(config, eyeballs.connector(), resolver)
}

#[cfg(test)]
#[path = "tls_tests.rs"]
mod tests;
