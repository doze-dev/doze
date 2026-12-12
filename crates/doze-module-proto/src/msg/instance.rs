//! What the host tells a module about an instance, and how the module describes running it.

use super::value::Node;
use minicbor::{Decode, Encode};
use std::collections::BTreeMap;

/// Where something listens: a Unix socket path, or a loopback TCP address (Windows backends, PLAN.md D13).
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum Address {
    #[n(0)]
    Unix(#[n(0)] String),
    #[n(1)]
    Tcp(#[n(0)] String),
}

/// A listener the host set up for the instance.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Granted {
    /// Where clients connect (host:port).
    #[n(0)]
    pub addr: String,
    #[n(1)]
    pub url: String,
    #[n(2)]
    pub hosts: Vec<String>,
    /// Where the engine itself must listen for this listener.
    #[n(3)]
    pub backend: Address,
}

/// A dependency that is up and held for the instance.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Dep {
    #[n(0)]
    pub name: String,
    #[n(1)]
    pub engine: String,
    #[n(2)]
    pub backend: Address,
    #[n(3)]
    pub url: Option<String>,
}

/// A resolved set of executables.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Toolchain {
    #[n(0)]
    pub engine: String,
    #[n(1)]
    pub full: String,
    #[n(2)]
    pub bin_dir: String,
    /// Tools found elsewhere than `bin_dir`, by logical name.
    #[n(3)]
    #[cbor(default)]
    pub tools: BTreeMap<String, String>,
}

/// One instance, as every per-instance call receives it.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct Instance {
    #[n(0)]
    pub name: String,
    #[n(1)]
    pub engine: String,
    /// The declared version ("17", "16.14"); empty for a versionless engine.
    #[n(2)]
    pub version: String,
    #[n(3)]
    pub data_dir: String,
    #[n(4)]
    pub socket_dir: String,
    /// The evaluated, schema-checked configuration block (without the core's own arguments).
    #[n(5)]
    pub spec: Node,
    /// The instance's host name ("db.shop.doze"); empty when the host gives no names.
    #[n(6)]
    pub host: String,
    #[n(7)]
    #[cbor(default)]
    pub listeners: BTreeMap<String, Granted>,
    #[n(8)]
    #[cbor(default)]
    pub deps: Vec<Dep>,
    /// Filled in for calls that run the engine's own tools (admin, console, converge).
    #[n(9)]
    pub toolchain: Option<Toolchain>,
    /// The directory of the file the block is declared in: a relative path in the block (ferret's `seed`, a postgres
    /// extension's `source`) is relative to it, as Go's `baseDir` was. Empty when the host has none.
    #[n(10)]
    #[cbor(default)]
    pub dir: String,
    /// The container engine the host hands a module that set `caps::CONTAINERS` (minor 4): `None` from an older
    /// host, for a module that did not ask, and when the host has no engine to give (the module then finds one
    /// itself). A socket the user gave in the module's own block wins over it.
    #[n(11)]
    #[cbor(default)]
    pub containers: Option<ContainerEngine>,
}

/// The label every container a module starts carries, so the host can stop and remove an instance's containers
/// (and only those): its value is [`ContainerEngine::owner`].
pub const OWNER_LABEL: &str = "dev.doze.owner";

/// The API a [`ContainerEngine`] speaks: the Docker Engine API, the only one today.
pub const DOCKER_API: &str = "docker";

/// A container engine the host hands an instance (minor 4).
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ContainerEngine {
    /// Where its API answers: the built-in engine's Docker socket.
    #[n(0)]
    pub socket: Address,
    /// The API spoken there: [`DOCKER_API`]. A module that does not know the value finds an engine itself.
    #[n(1)]
    pub api: String,
    /// The name a container uses to reach the host, and so the module (the instance's own `.doze` name when the
    /// host gives names, else `host.docker.internal`, which the built-in engine serves as the host).
    #[n(2)]
    pub host_name: String,
    /// The value of [`OWNER_LABEL`] on each container the instance starts (`<module>/<instance>.<stack>`): the host
    /// stops those carrying it when the instance stops, and removes them when its data is removed. Unique on the
    /// machine, so two stacks' instances of the same name never touch each other's.
    #[n(3)]
    pub owner: String,
}

/// What a listener carries (minor 5). A listener from an older side, which has no such field, is TCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Encode, Decode)]
#[cbor(index_only)]
pub enum Transport {
    #[n(0)]
    #[default]
    Tcp,
    #[n(1)]
    Udp,
    /// Both on one port number (a DNS server: UDP, and TCP for long answers).
    #[n(2)]
    Both,
}

impl Transport {
    /// Whether it carries TCP.
    pub fn tcp(self) -> bool {
        self != Transport::Udp
    }

    /// Whether it carries UDP.
    pub fn udp(self) -> bool {
        self != Transport::Tcp
    }

    /// Whether two listeners on one port number would both want a protocol.
    pub fn overlaps(self, other: Transport) -> bool {
        (self.tcp() && other.tcp()) || (self.udp() && other.udp())
    }

    /// The word doze.hcl's `protocol` takes for it.
    pub fn word(self) -> &'static str {
        match self {
            Transport::Tcp => "tcp",
            Transport::Udp => "udp",
            Transport::Both => "both",
        }
    }

    /// The transport a doze.hcl word names.
    pub fn from_word(w: &str) -> Option<Transport> {
        match w {
            "tcp" => Some(Transport::Tcp),
            "udp" => Some(Transport::Udp),
            "both" => Some(Transport::Both),
            _ => None,
        }
    }
}

/// A listener the module wants (protocol 1's `Network`). `Default` is a TCP listener with no name: build one with
/// `..Listener::default()` so a field added in a later minor needs no change.
#[derive(Debug, Clone, PartialEq, Eq, Default, Encode, Decode)]
pub struct Listener {
    #[n(0)]
    pub name: String,
    /// The conventional port (0 for "main": the instance's own port).
    #[n(1)]
    pub port: u16,
    #[n(2)]
    pub http: bool,
    #[n(3)]
    #[cbor(default)]
    pub routes: Vec<String>,
    /// The engine cannot listen on a Unix socket (temporal's gRPC server, the ferret gateway, kafka): the host grants
    /// it a loopback TCP backend even where it grants others sockets (D13).
    #[n(4)]
    #[cbor(default)]
    pub tcp: bool,
    /// What it carries (minor 5). An older host reads every listener as TCP, so a module whose listener is UDP checks
    /// the agreed minor (`Version::has(5)`) and says it needs a newer doze otherwise.
    #[n(5)]
    #[cbor(default)]
    pub transport: Transport,
    /// Clients are handed this listener's address and dial it again themselves (a Kafka-compatible broker's
    /// advertised listener; minor 5). With names off that address is this machine's loopback, which a container cannot
    /// use, so the host says so when a container reads the instance. An older host ignores it.
    #[n(6)]
    #[cbor(default)]
    pub hands_back: bool,
}

/// The connection string doze surfaces for an instance.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Connection {
    /// The conventional variable name (DATABASE_URL).
    #[n(0)]
    pub env_var: String,
    #[n(1)]
    pub url: String,
    /// More variables a client of this engine needs (aws: AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY, AWS_REGION). The
    /// module says so; protocol 1's core guessed it from an `AWS_ENDPOINT_URL` prefix.
    #[n(2)]
    #[cbor(default)]
    pub env: BTreeMap<String, String>,
}

/// One structural object an instance manages (role, database, queue). `hash` is defined by the protocol: SHA-256 of the
/// canonical CBOR of the object's declared fields, first 12 hex digits (protocol.md row 15).
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Object {
    #[n(0)]
    pub kind: String,
    #[n(1)]
    pub name: String,
    #[n(2)]
    pub hash: String,
}
