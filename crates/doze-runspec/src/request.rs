use std::collections::BTreeMap;

use doze_oci::Platform;
use serde::{Deserialize, Serialize};

use crate::ports::PortMapping;
use crate::restart::RestartPolicy;
use crate::ulimit::Ulimit;

/// What the user asked for when creating a container, in the engine's own terms (not Docker's JSON).
///
/// Everything is optional; the default request runs the image as the image says.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContainerRequest {
    /// The command (`docker run IMAGE cmd...`). `None` is "not given"; empty counts as not given too, as in Docker.
    pub command: Option<Vec<String>>,
    /// The entrypoint override. `None` keeps the image's; `Some([])` and `Some([""])` both remove it, and they
    /// differ in whether the image's CMD survives (see [`crate::resolve`]).
    pub entrypoint: Option<Vec<String>>,
    /// `NAME=value` to set, or a bare `NAME` to take from the client's environment.
    pub env: Vec<String>,
    /// `user`, `uid`, `user:group` and the other forms; `None` keeps the image's.
    pub user: Option<String>,
    /// Extra groups, by name or number (`--group-add`).
    pub group_add: Vec<String>,
    /// The working directory; `None` keeps the image's.
    pub working_dir: Option<String>,
    /// The host name; `None` is the first 12 characters of the container id.
    pub hostname: Option<String>,
    /// The NIS domain name.
    pub domainname: Option<String>,
    /// Whether the process gets a terminal.
    pub tty: bool,
    /// Whether standard input stays open.
    pub open_stdin: bool,
    /// Labels; these win over the image's.
    pub labels: BTreeMap<String, String>,
    /// The signal that asks the container to stop, by name or number.
    pub stop_signal: Option<String>,
    /// Seconds to wait after the stop signal before killing; `None` is 10.
    pub stop_timeout: Option<i64>,
    /// Whether an init process is PID 1 in front of the command; `None` is the engine's default.
    pub init: Option<bool>,
    /// All capabilities, all devices, nothing masked.
    pub privileged: bool,
    /// Whether the root file system is mounted read-only.
    pub read_only_rootfs: bool,
    /// Capabilities to add (`NET_ADMIN`, `CAP_NET_ADMIN`, `ALL`).
    pub cap_add: Vec<String>,
    /// Capabilities to drop.
    pub cap_drop: Vec<String>,
    /// `--security-opt` values, as written.
    pub security_opts: Vec<String>,
    /// Kernel settings for the container's namespaces.
    pub sysctls: BTreeMap<String, String>,
    /// Resource limits of the process.
    pub ulimits: Vec<Ulimit>,
    /// Memory, CPU and process limits.
    pub resources: Resources,
    /// Mounts, from `-v` and `--mount` alike.
    pub mounts: Vec<Mount>,
    /// `--tmpfs`: path to comma-separated options.
    pub tmpfs: BTreeMap<String, String>,
    /// Host devices to pass in.
    pub devices: Vec<Device>,
    /// `name:address` lines for `/etc/hosts`; the address may be `host-gateway`.
    pub extra_hosts: Vec<String>,
    /// DNS servers.
    pub dns: Vec<String>,
    /// DNS search domains.
    pub dns_search: Vec<String>,
    /// DNS resolver options.
    pub dns_options: Vec<String>,
    /// Which network the container joins.
    pub network_mode: NetworkMode,
    /// Published ports, from [`crate::parse_port_spec`].
    pub ports: Vec<PortMapping>,
    /// Ports to mark as exposed (`--expose`), as `80` or `80/udp`.
    pub expose: Vec<String>,
    /// What to do when the container exits.
    pub restart: RestartPolicy,
    /// A health check that overrides the image's, field by field.
    pub healthcheck: Option<HealthOverride>,
    /// The platform asked for; the image must fit it.
    pub platform: Option<Platform>,
    /// Further networks to join at start, after the one `network_mode` names (`--network` given more than once).
    pub extra_networks: Vec<String>,
    /// Extra names on the network (`--network-alias`).
    pub network_aliases: Vec<String>,
    /// A fixed IPv4 address on the network (`--ip`).
    pub ipv4_address: Option<String>,
    /// A fixed IPv6 address on the network (`--ip6`).
    pub ipv6_address: Option<String>,
    /// A fixed Ethernet address (`--mac-address`).
    pub mac_address: Option<String>,
    /// Legacy links, `name` or `name:alias` (`--link`).
    pub links: Vec<String>,
}

/// Memory, CPU and process limits. Zero means "not set" throughout, as in Docker's API.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    /// Memory limit in bytes.
    pub memory: i64,
    /// Memory plus swap in bytes; -1 is unlimited swap.
    pub memory_swap: i64,
    /// Soft memory limit in bytes.
    pub memory_reservation: i64,
    /// CPUs in units of a billionth (`--cpus 1.5` is 1,500,000,000).
    pub nano_cpus: i64,
    /// Relative CPU weight in cgroup v1 shares (2 to 262144).
    pub cpu_shares: i64,
    /// The CPUs the container may run on (`0-2,4`).
    pub cpuset_cpus: String,
    /// The most processes; -1 is unlimited.
    pub pids_limit: Option<i64>,
    /// The size of `/dev/shm` in bytes; `None` is 64 MiB.
    pub shm_size: Option<i64>,
    /// The out-of-memory score adjustment of the process (-1000 to 1000).
    pub oom_score_adj: i32,
    /// Whether the out-of-memory killer is asked to spare the container.
    pub oom_kill_disable: bool,
}

/// One mount the user asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mount {
    /// A host path mounted into the container.
    Bind {
        /// The path on the host.
        source: String,
        /// The path in the container.
        target: String,
        /// Whether the container may not write to it.
        read_only: bool,
        /// How mounts made under it travel; `None` is `rprivate`.
        propagation: Option<Propagation>,
    },
    /// A volume kept by the engine.
    Volume {
        /// Its name; `None` is an anonymous volume.
        name: Option<String>,
        /// The path in the container.
        target: String,
        /// Whether the container may not write to it.
        read_only: bool,
        /// Whether the image's content at the path is NOT copied into an empty volume.
        nocopy: bool,
        /// A directory inside the volume to mount in place of its root.
        subpath: Option<String>,
    },
    /// Memory-backed scratch space.
    Tmpfs {
        /// The path in the container.
        target: String,
        /// Its size in bytes; 0 is the kernel's default (half of memory).
        size_bytes: i64,
        /// Its permission bits; 0 is the kernel's default (1777).
        mode: u32,
        /// Whether the container may not write to it.
        read_only: bool,
    },
}

impl Mount {
    /// The path in the container, as written.
    #[must_use]
    pub fn target(&self) -> &str {
        match self {
            Self::Bind { target, .. }
            | Self::Volume { target, .. }
            | Self::Tmpfs { target, .. } => target,
        }
    }

    /// Docker's name for the kind of mount, as its error messages print it.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Bind { .. } => "bind",
            Self::Volume { .. } => "volume",
            Self::Tmpfs { .. } => "tmpfs",
        }
    }
}

/// How mount events travel between a bind mount and where it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Propagation {
    /// `private`
    Private,
    /// `rprivate`, the default.
    RPrivate,
    /// `shared`
    Shared,
    /// `rshared`
    RShared,
    /// `slave`
    Slave,
    /// `rslave`
    RSlave,
}

impl Propagation {
    /// The mount option of this mode.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::RPrivate => "rprivate",
            Self::Shared => "shared",
            Self::RShared => "rshared",
            Self::Slave => "slave",
            Self::RSlave => "rslave",
        }
    }

    /// Reads a mode by its mount option.
    ///
    /// # Errors
    /// Text that is not one of the six modes, in Docker's wording.
    pub fn parse(text: &str) -> Result<Self, crate::Error> {
        Ok(match text {
            "private" => Self::Private,
            "rprivate" => Self::RPrivate,
            "shared" => Self::Shared,
            "rshared" => Self::RShared,
            "slave" => Self::Slave,
            "rslave" => Self::RSlave,
            other => {
                return Err(crate::Error::invalid(format!(
                    "invalid propagation mode: {other}"
                )));
            }
        })
    }
}

/// A host device passed into the container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// The device on the host (`/dev/fuse`).
    pub host_path: String,
    /// Where it appears in the container.
    pub container_path: String,
    /// Some of `r`, `w`, `m` (read, write, mknod).
    pub permissions: String,
}

/// Which network a container joins.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NetworkMode {
    /// The default bridge network.
    #[default]
    Bridge,
    /// The host's own network namespace.
    Host,
    /// No network but loopback.
    None,
    /// The network namespace of another container.
    Container(String),
    /// A user-defined network, by name.
    Named(String),
}

impl NetworkMode {
    /// Reads `--network`: `bridge`, `default` or empty, `host`, `none`, `container:<id>`, or a network's name.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text {
            "" | "default" | "bridge" => Self::Bridge,
            "host" => Self::Host,
            "none" => Self::None,
            other => match other.strip_prefix("container:") {
                Some(id) => Self::Container(id.to_owned()),
                None => Self::Named(other.to_owned()),
            },
        }
    }
}

/// A health check given with the request. Fields left empty or zero fall back to the image's, as in Docker.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HealthOverride {
    /// `["CMD", ...]`, `["CMD-SHELL", "..."]` or `["NONE"]`.
    pub test: Vec<String>,
    /// Nanoseconds between probes.
    pub interval: i64,
    /// Nanoseconds one probe may take.
    pub timeout: i64,
    /// Nanoseconds after start in which failures do not count.
    pub start_period: i64,
    /// Nanoseconds between probes during the start period.
    pub start_interval: i64,
    /// Failures in a row that make the container unhealthy.
    pub retries: i64,
}
