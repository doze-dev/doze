//! The web console beside the broker: bound before anything is created (not the data directory, not its lock file),
//! served until the broker is told to stop.
//!
//! The default address is `127.0.0.1:9093`, the Kafka port plus one, and a default that cannot be had (a second broker
//! on the machine has it) leaves the broker running without a console and says so: an optional page does not stop a
//! broker. An address the operator gave that cannot be bound stops the start with exit 2, as every start that cannot
//! be honoured does. `--console=false` leaves the broker exactly as it was before there was a console.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use kafka_broker::Broker;
use kafka_server::{Config as ServerConfig, Running as Kafka};
use kafka_storage::fs::RealFs;
use tokio::net::TcpListener;

use crate::cli::{Console, DEFAULT_CONSOLE_ADDR};

/// A console that is bound and not yet serving.
#[derive(Debug)]
pub(crate) struct Bound {
    listener: TcpListener,
}

/// A console that is serving.
#[derive(Debug)]
pub(crate) struct Serving(kafka_console::Running);

/// Where the console listens, from `--console-addr`: a host name is resolved, an empty host is every interface.
async fn resolve(addr: &str) -> Result<SocketAddr> {
    let text = if addr.starts_with(':') {
        format!("0.0.0.0{addr}")
    } else {
        addr.to_owned()
    };
    tokio::net::lookup_host(&text)
        .await
        .with_context(|| format!("console address {addr:?}"))?
        .next()
        .with_context(|| format!("console address {addr:?} names no address"))
}

/// Binds the console's listener, if there is to be one. `Err` is a start that must stop (exit 2): an address the operator
/// chose that cannot be had.
pub(crate) async fn bind(console: &Console) -> Result<Option<Bound>> {
    bind_with_default(console, DEFAULT_CONSOLE_ADDR).await
}

/// [`bind`] with the default address given, so a test can make it busy.
async fn bind_with_default(console: &Console, default: &str) -> Result<Option<Bound>> {
    if !console.enabled {
        tracing::info!("the console is off (--console=false)");
        return Ok(None);
    }
    let explicit = console.addr.as_deref();
    let wanted = explicit.unwrap_or(default);
    let bound = async {
        let addr = resolve(wanted).await?;
        TcpListener::bind(addr)
            .await
            .with_context(|| format!("binding the console to {addr}"))
    }
    .await;
    match (bound, explicit) {
        (Ok(listener), _) => Ok(Some(Bound { listener })),
        (Err(e), Some(_)) => Err(e.context("config: the console address cannot be used")),
        (Err(e), None) => {
            tracing::warn!(
                "the console is off: {e:#} (give --console-addr another address, or --console=false to stop saying this)"
            );
            Ok(None)
        }
    }
}

/// What the console is told of how the broker was started.
fn facts(
    server: &ServerConfig,
    kafka: &Kafka,
    listener: &kafka_broker::Listener,
    console: &SocketAddr,
    allow: &[String],
) -> kafka_console::Facts {
    kafka_console::Facts {
        listen: kafka.local_addr(),
        advertised_host: listener.advertised_host.clone(),
        advertised_port: u16::try_from(listener.advertised_port).unwrap_or(0),
        #[cfg(feature = "tls")]
        tls: server.tls.is_some(),
        #[cfg(not(feature = "tls"))]
        tls: false,
        sasl: server
            .sasl
            .as_ref()
            .map(|a| a.offered().iter().map(|m| m.name().to_owned()).collect())
            .unwrap_or_default(),
        kafka_major: server.profile.major().get(),
        allow_hosts: allow.to_vec(),
        unprotected: !console.ip().is_loopback(),
    }
}

/// How the broker was started, as far as Settings and Access say it: the flags, where the console listens, the certificate's
/// file (never the key's), and how long a failed login waits.
fn start_facts(
    server: &ServerConfig,
    console: &Console,
    addr: &SocketAddr,
    flags: Vec<kafka_console::model::SettingsFlag>,
) -> kafka_console::facts_start::StartFacts {
    kafka_console::facts_start::StartFacts {
        flags,
        console_addr: Some(addr.to_string()),
        #[cfg(feature = "tls")]
        tls_cert: server
            .tls
            .as_ref()
            .map(|t| t.cert_file().display().to_string()),
        #[cfg(not(feature = "tls"))]
        tls_cert: None,
        failed_login_delay: server.sasl.as_ref().map(|_| server.timeouts.failed_login),
        console_unprotected: console.unprotected,
    }
}

/// The door a console served beyond loopback has without `--console-unprotected`: the start let it be only because nothing
/// guarded the broker, and only the ACLs can change that later, so it closes to other machines while there are any.
/// `None` for a loopback console and for one the person accepted with `--console-unprotected`.
fn door(console: &Console, addr: &SocketAddr) -> Option<kafka_console::door::Door> {
    if addr.ip().is_loopback() || console.unprotected {
        return None;
    }
    let path = kafka_console::base::Base::new(&console.prefix).url("/");
    // A console on every interface is on loopback too; one on a single address is not.
    let local = match addr.ip() {
        std::net::IpAddr::V4(ip) if ip.is_unspecified() => {
            Some(format!("http://127.0.0.1:{}{path}", addr.port()))
        }
        std::net::IpAddr::V6(ip) if ip.is_unspecified() => {
            Some(format!("http://localhost:{}{path}", addr.port()))
        }
        _ => None,
    };
    Some(kafka_console::door::Door { local })
}

/// What the console is given beside the broker: the recorder, the flags, the Lab's fault table and the registry.
pub(crate) type Extras = (
    Option<Arc<kafka_console::Recorder>>,
    Vec<kafka_console::model::SettingsFlag>,
    Option<Arc<kafka_server::fault::FaultTable>>,
    kafka_console::schemas::Schemas,
);

impl Bound {
    /// Starts serving: from here the console reads and acts on `broker` as `User:__console`.
    pub(crate) fn serve(
        self,
        console: &Console,
        server: &ServerConfig,
        kafka: &Kafka,
        broker: &Arc<Broker<RealFs>>,
        (recorder, flags, lab, schemas): Extras,
    ) -> Result<Serving> {
        let addr = self.listener.local_addr()?;
        let listener = server.advertise(kafka.local_addr());
        let facts = facts(server, kafka, &listener, &addr, &console.allow_hosts);
        let start = start_facts(server, console, &addr, flags);
        let backend = kafka_console::Backend::new(Arc::clone(broker), listener, server.profile);
        let mut live = kafka_console::Live::new(backend, facts)
            .with_start(start)
            .with_schemas(schemas);
        if let Some(r) = recorder {
            live = live.with_recorder(r);
        }
        if let Some(table) = lab {
            live = live.with_lab(table);
        }
        if let Some(door) = door(console, &addr) {
            live = live.with_door(door);
        }
        let source = kafka_console::Source::Live(Box::new(live));
        let settings = kafka_console::Settings {
            addr,
            prefix: console.prefix.clone(),
            allow_hosts: console.allow_hosts.clone(),
        };
        let running = kafka_console::start_on(self.listener, source, settings)?;
        tracing::info!(addr = %running.local_addr(), prefix = %console.prefix, "the console is listening");
        Ok(Serving(running))
    }
}

impl Serving {
    /// Stops the console: every open stream ends.
    pub(crate) async fn shutdown(self) {
        self.0.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn console(enabled: bool, addr: Option<&str>) -> Console {
        Console {
            enabled,
            addr: addr.map(str::to_owned),
            ..Console::default()
        }
    }

    #[tokio::test]
    async fn a_default_address_that_is_taken_leaves_the_broker_with_no_console() {
        let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let busy = taken.local_addr().unwrap().to_string();
        assert!(
            bind_with_default(&console(true, None), &busy)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn an_address_the_operator_gave_that_is_taken_is_an_error_that_says_so() {
        let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let busy = taken.local_addr().unwrap().to_string();
        let e = bind_with_default(&console(true, Some(&busy)), "127.0.0.1:0")
            .await
            .unwrap_err();
        assert!(
            format!("{e:#}").contains("the console address cannot be used"),
            "{e:#}"
        );
    }

    #[tokio::test]
    async fn a_console_that_is_off_binds_nothing_and_a_free_address_is_bound() {
        let off = console(false, Some("127.0.0.1:1"));
        assert!(
            bind_with_default(&off, "127.0.0.1:1")
                .await
                .unwrap()
                .is_none()
        );
        let bound = bind_with_default(&console(true, Some("127.0.0.1:0")), "x")
            .await
            .unwrap()
            .unwrap();
        assert!(bound.listener.local_addr().unwrap().ip().is_loopback());
    }

    #[test]
    fn a_console_beyond_loopback_has_a_door_unless_unprotected_and_says_where_this_machine_finds_it()
     {
        let at = |addr: &str, unprotected: bool, prefix: &str| {
            let c = Console {
                unprotected,
                prefix: prefix.to_owned(),
                ..Console::default()
            };
            door(&c, &addr.parse().unwrap()).map(|d| d.local)
        };
        assert_eq!(at("127.0.0.1:9093", false, "/"), None);
        assert_eq!(at("[::1]:9093", false, "/"), None);
        assert_eq!(at("0.0.0.0:9093", true, "/"), None);
        assert_eq!(
            at("0.0.0.0:9093", false, "/"),
            Some(Some("http://127.0.0.1:9093/".to_owned()))
        );
        assert_eq!(
            at("0.0.0.0:9093", false, "/kafka"),
            Some(Some("http://127.0.0.1:9093/kafka/".to_owned()))
        );
        assert_eq!(
            at("[::]:9093", false, "/"),
            Some(Some("http://localhost:9093/".to_owned()))
        );
        // On one network address only: there is no loopback console to point to.
        assert_eq!(at("192.168.1.5:9093", false, "/"), Some(None));
    }

    #[tokio::test]
    async fn an_empty_host_is_every_interface_and_a_name_is_resolved() {
        assert_eq!(resolve(":0").await.unwrap(), "0.0.0.0:0".parse().unwrap());
        assert!(resolve("localhost:9093").await.unwrap().ip().is_loopback());
        assert!(resolve("no-such-host.invalid:1").await.is_err());
    }
}
