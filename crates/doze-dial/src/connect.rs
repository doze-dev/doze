//! The race as ureq's TCP step (feature `ureq`): in place of ureq's own connector, which tries a host's addresses one
//! after another and lets a black-holed IPv6 address spend the connect budget before IPv4 is tried.

use crate::race::{self, Dial, Tried};
use crate::socket::Socket;
use std::time::Duration;
use ureq::unversioned::transport::{
    ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, RustlsConnector,
    Transport,
};

/// The whole connector chain for `ureq::Agent::with_parts`: ureq's default chain (without SOCKS, which doze does not
/// build), with the race in place of its TCP step. `ceiling` is the longest a connection may take to open, across
/// all of a host's addresses, when the request sets no connect timeout of its own (see [`Eyeballs::ceiling`]).
pub fn connector(ceiling: Duration) -> impl Connector {
    Eyeballs::new(ceiling).connector()
}

/// ureq's TCP step, racing the families. A connection a CONNECT proxy already opened is passed on as it is.
#[derive(Debug, Clone, Copy)]
pub struct Eyeballs {
    /// The whole race's time when ureq gives the connection none: a request with `timeout_connect` (or a global
    /// timeout) is bounded by what is left of that instead.
    pub ceiling: Duration,
    /// How long one attempt has before the next starts beside it.
    pub delay: Duration,
    /// How one connection is opened; the tests swap it for one that stands in for a network.
    pub dial: Dial,
}

impl Eyeballs {
    /// The real one: [`race::ATTEMPT_DELAY`] between attempts, each a real connection.
    pub const fn new(ceiling: Duration) -> Eyeballs {
        Eyeballs {
            ceiling,
            delay: race::ATTEMPT_DELAY,
            dial: race::dial,
        }
    }

    /// The chain around this step: see [`connector`].
    pub fn connector(self) -> impl Connector {
        ().chain(ConnectProxyConnector::default())
            .chain(self)
            .chain(RustlsConnector::default())
    }
}

/// A race that opened nothing, and the host it was to: the request's own, or a CONNECT proxy's (ureq runs the chain
/// again to reach the proxy). It travels inside `ureq::Error::Io`; [`Raced::of`] finds it there. Shown, it is the
/// account alone ([`Tried`]); what to say about the host is the caller's.
#[derive(Debug)]
pub struct Raced {
    /// The host the addresses were for.
    pub host: String,
    /// Every address tried and how each ended.
    pub tried: Tried,
}

impl Raced {
    /// The race's account, when `e` is one.
    pub fn of(e: &ureq::Error) -> Option<&Raced> {
        let ureq::Error::Io(io) = e else { return None };
        io.get_ref()?.downcast_ref::<Raced>()
    }
}

impl std::fmt::Display for Raced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.tried.fmt(f)
    }
}

impl std::error::Error for Raced {}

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
        // What is left of the connect budget (ureq has taken the lookup's time off it), or the caller's ceiling.
        let within = details.timeout.not_zero().map_or(self.ceiling, |d| *d);
        let stream =
            race::race(&details.addrs, within, self.delay, self.dial).map_err(|tried| {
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    //! The chain as a caller gets it, on loopback: no TLS provider, no trust store, no network.

    use super::*;
    use std::io::{self, Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicU64, Ordering};
    use ureq::Agent;
    use ureq::unversioned::resolver::DefaultResolver;

    /// A local server answering one request with `body`; its address.
    fn serve(body: &'static str) -> SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut req = [0u8; 2048];
            let _ = s.read(&mut req);
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
        });
        addr
    }

    fn agent(connector: impl Connector) -> Agent {
        Agent::with_parts(
            Agent::config_builder().build(),
            connector,
            DefaultResolver::default(),
        )
    }

    /// What a registry on localhost needs: plain http goes through the whole chain, the rustls step included, with
    /// no crypto provider set anywhere.
    #[test]
    fn plain_http_passes_through_the_chain() {
        let addr = serve("plain");
        let mut resp = agent(connector(Duration::from_secs(20)))
            .get(format!("http://{addr}/v2/"))
            .call()
            .unwrap();
        assert_eq!(resp.body_mut().read_to_string().unwrap(), "plain");
    }

    /// The time the last stubbed dial was given, in milliseconds.
    static GIVEN_MS: AtomicU64 = AtomicU64::new(0);

    /// A network where every host says no, at once; it notes the time it was given.
    fn refuse(_: SocketAddr, within: Duration) -> io::Result<TcpStream> {
        GIVEN_MS.store(within.as_millis() as u64, Ordering::SeqCst);
        Err(io::ErrorKind::ConnectionRefused.into())
    }

    /// One test, so the note above has one writer. A race nothing won reaches the caller as [`Raced`], with the host
    /// and the account; the race has the caller's ceiling when the request sets no connect timeout, and the
    /// request's own when it does.
    #[test]
    fn a_lost_race_names_the_host_and_is_bounded_by_the_ceiling_or_the_requests_timeout() {
        let refusing = Eyeballs {
            dial: refuse,
            ..Eyeballs::new(Duration::from_secs(20))
        };
        let agent = agent(refusing.connector());

        let e = agent.get("http://127.0.0.1:9/v2/").call().unwrap_err();
        let raced = Raced::of(&e).unwrap_or_else(|| panic!("{e:?}"));
        assert_eq!(raced.host, "127.0.0.1");
        assert_eq!(raced.to_string(), "IPv4 127.0.0.1:9 refused");
        assert_eq!(raced.tried.to_string(), raced.to_string());
        // The ceiling, less the moment the race took to start: more than any request below asks for.
        let given = GIVEN_MS.load(Ordering::SeqCst);
        assert!((10_000..=20_000).contains(&given), "{given}");

        let e = agent
            .get("http://127.0.0.1:9/v2/")
            .config()
            .timeout_connect(Some(Duration::from_secs(3)))
            .build()
            .call()
            .unwrap_err();
        assert!(Raced::of(&e).is_some(), "{e:?}");
        // What is left of the 3 s once ureq has looked the name up.
        let given = GIVEN_MS.load(Ordering::SeqCst);
        assert!((1..=3_000).contains(&given), "{given}");

        assert!(Raced::of(&ureq::Error::HostNotFound).is_none());
    }
}
