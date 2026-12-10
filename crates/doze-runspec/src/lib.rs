//! What to start for a container, worked out from its image and what the user asked for. No I/O at all.
//!
//! Doze Containers' guest agent starts containers itself (`clone3` into namespaces and a cgroup; no runc, no
//! dockerd), so the decisions Docker and runc make between them on the way to `execve` are made here, as pure
//! functions: values and file CONTENTS in, plans as data out. The agent that acts on the plans is another crate.
//! Where clients can see a difference, the behaviour and the wording of errors follow Moby and runc.
//! `tests/oracle` holds recordings of what a real Docker engine did for some 250 `docker run` lines, and
//! `tests/oracle.rs` holds the crate to them field by field; `NOTES.md` lists what differs on purpose and what no
//! recording covers.
//!
//! In the order an engine uses them:
//!
//! - [`ContainerRequest`]: what the user asked for, with the small parsers that fill it ([`parse_signal`],
//!   [`parse_ulimit`], [`parse_port_spec`], [`parse_restart_policy`], [`NetworkMode::parse`]).
//! - [`resolve`]: image config plus request gives a [`ProcessSpec`]: argv, environment, working directory, stop
//!   signal, labels, exposed ports, health check.
//! - [`resolve_user`] over the contents of `/etc/passwd` and `/etc/group`, then [`with_home`].
//! - [`look_path`]: which file `argv[0]` is, or Docker's "executable file not found" error.
//! - [`capabilities`] and [`capability_sets`]; [`check_sysctl`]; [`parse_security_opts`].
//! - [`cgroup_plan`]: cgroup v2 file names and contents.
//! - [`mount_plan`]: every mount, device node, masked path and volume copy-up decision, in order.
//! - [`hosts_file`], [`hostname_file`], [`resolv_conf_file`]: the generated files, as bytes.
//! - [`RestartState`] and [`Health`]: the state machines that run while the container does.
//!
//! Or all of the planning at once: [`RunPlan::new`] makes every one of those calls and returns the one value the
//! engine hands the agent.
//!
//! Networking is in [`net`]: networks, addresses, names, published ports and firewall intent as data, with a
//! [`net::NetPlan`] per container that [`RunPlan::with_net`] adds to the run plan.

mod caps;
mod cgroup;
mod env;
mod error;
mod files;
mod health;
mod health_state;
pub mod known;
mod lookpath;
mod mounts;
pub mod net;
mod plan;
mod ports;
mod request;
mod resolve;
mod restart;
mod rootfs;
mod security;
mod signal;
mod sysctl;
mod tmpfs;
pub mod trust;
mod ulimit;
mod user;

pub use caps::{Capability, CapabilitySets, capabilities, capability_sets};
pub use cgroup::{CgroupPlan, cgroup_plan, cpu_weight};
pub use env::{DEFAULT_PATH, EnvInputs, env_value, merge_env, with_home};
pub use error::Error;
pub use files::{
    DnsOverrides, HOST_GATEWAY, HostsInputs, ResolvConf, hostname_file, hosts_file,
    parse_extra_host, parse_resolv_conf, resolv_conf_file,
};
pub use health::{HealthConfig, resolve_health};
pub use health_state::{
    Health, HealthEvent, HealthStatus, MAX_LOG_ENTRIES, MAX_OUTPUT_BYTES, ProbeResult,
};
pub use lookpath::{FileKind, look_path};
pub use mounts::{GeneratedFile, MountSource, PlannedMount};
pub use plan::{DeviceKind, DeviceRule, EtcFiles, Facts, RunPlan, device_rules};
pub use ports::{HostPort, PortMapping, Protocol, parse_expose, parse_port_range, parse_port_spec};
pub use request::{
    ContainerRequest, Device, HealthOverride, Mount, NetworkMode, Propagation, Resources,
};
pub use resolve::{Host, INIT_PATH, ProcessSpec, resolve};
pub use restart::{
    Exit, RestartDecision, RestartPolicy, RestartState, parse_restart_policy, starts_with_engine,
};
pub use rootfs::{DeviceNode, MASKED_PATHS, MountPlan, READ_ONLY_PATHS, mount_plan};
pub use security::{Seccomp, Security, parse_security_opts};
pub use signal::{Signal, parse_signal};
pub use sysctl::{SysctlHost, SysctlScope, check_sysctl, sysctl_path};
pub use ulimit::{Ulimit, parse_ulimit};
pub use user::{ExecUser, MAX_ID, resolve_user};
