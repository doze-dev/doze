//! The in-process client (feature `tls`): `ureq` over `rustls` with `ring`, certificates checked against this machine's
//! own trust store (the keychain, /etc/ssl, the Windows store), so a proxy a company trusts is trusted here too. Not a
//! bundled root list: `webpki-roots` is CDLA-Permissive-2.0, outside the licences deny.toml allows.
//!
//! Connections open by racing the host's IPv6 and IPv4 addresses ([`super::eyeballs`]), in place of ureq's own TCP
//! connector, which tries them one after another and let a black-holed IPv6 spend the registry's whole budget.

use super::eyeballs::{self, Dial, Tried};
use super::socket::Socket;
use super::{Budget, CONNECT, Failure, TOO_BIG, UNTRUSTED, dns_failure, no_connection, timed_out};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, Resolver};
use ureq::unversioned::transport::{
    ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, RustlsConnector,
    Transport,
};

pub(super) fn get(url: &str, budget: Budget, limit: u64) -> Result<Vec<u8>, Failure> {
    request(agent(), url, budget, limit)
}

fn request(agent: &ureq::Agent, url: &str, budget: Budget, limit: u64) -> Result<Vec<u8>, Failure> {
    let timeout = budget.whole;
    let mut resp = agent
        .get(url)
        .config()
        .timeout_global(Some(timeout))
        // The whole race's: every address's attempt ends by it (eyeballs.rs).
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

/// A race that opened nothing, and the host it was to: the request's own, or a CONNECT proxy's (ureq runs the chain
/// again to reach the proxy).
#[derive(Debug)]
struct Raced {
    host: String,
    tried: Tried,
}

impl std::fmt::Display for Raced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.tried.fmt(f)
    }
}

impl std::error::Error for Raced {}

/// The race's account, when `e` is one: every address and how each ended, naming the proxy when it was the proxy
/// that could not be reached.
fn raced(e: &ureq::Error, url: &str) -> Option<String> {
    let ureq::Error::Io(io) = e else { return None };
    let r = io.get_ref()?.downcast_ref::<Raced>()?;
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

/// ureq's TCP step, racing the families. A connection a CONNECT proxy already opened is passed on as it is.
#[derive(Debug, Clone, Copy)]
struct Eyeballs {
    delay: Duration,
    dial: Dial,
}

impl Eyeballs {
    const REAL: Eyeballs = Eyeballs {
        delay: eyeballs::ATTEMPT_DELAY,
        dial: eyeballs::dial,
    };
}

impl<In: Transport> Connector<In> for Eyeballs {
    type Out = Either<In, Socket>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        if let Some(t) = chained {
            return Ok(Some(Either::A(t)));
        }
        // What is left of the connect budget (ureq has taken the lookup's time off it), or doze's ceiling.
        let within = details.timeout.not_zero().map_or(CONNECT, |d| *d);
        let stream =
            eyeballs::race(&details.addrs, within, self.delay, self.dial).map_err(|tried| {
                let host = details.uri.host().unwrap_or_default().to_owned();
                ureq::Error::Io(std::io::Error::other(Raced { host, tried }))
            })?;
        let config = details.config;
        if config.no_delay() {
            stream.set_nodelay(true)?;
        }
        let buffers = LazyBuffers::new(config.input_buffer_size(), config.output_buffer_size());
        let socket = Socket::new(stream, buffers);
        // As ureq's own connector: `Agent::shutdown` can then interrupt I/O blocked on it.
        (details.register_shutdown)(socket.shutdown_handle())?;
        Ok(Some(Either::B(socket)))
    }
}

/// One agent for the run, built on first use: loading the trust store is the slow part, and only a command that goes
/// out pays for it.
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| agent_with(Eyeballs::REAL, DefaultResolver::default()))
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
    // ureq's default chain (without SOCKS, which doze does not build), with the race in place of its TCP step.
    let connector =
        ().chain(ConnectProxyConnector::default())
            .chain(eyeballs)
            .chain(RustlsConnector::default());
    ureq::Agent::with_parts(config, connector, resolver)
}

#[cfg(test)]
#[path = "tls_tests.rs"]
mod tests;
