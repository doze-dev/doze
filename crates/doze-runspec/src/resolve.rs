use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use doze_oci::{ImageConfig, RuntimeConfig};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::env::{EnvInputs, merge_env};
use crate::error::clean_path;
use crate::files::{check_dns_servers, parse_extra_host};
use crate::health::{HealthConfig, resolve_health};
use crate::ports::parse_expose;
use crate::request::{ContainerRequest, NetworkMode};
use crate::security::{Security, parse_security_opts};
use crate::signal::{Signal, parse_signal};
use crate::sysctl::{SysctlHost, check_sysctl};

/// What `resolve` needs to know that is neither the image nor the request.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Host {
    /// The new container's id; its first 12 characters are the default host name.
    pub container_id: String,
    /// The environment of the client that asked, for `-e NAME` with no value.
    pub client_env: BTreeMap<String, String>,
    /// The host's own name, which a container on the host network takes.
    pub hostname: String,
}

/// Exactly what process to start, and the settings of the container that are decided by merging the image's
/// configuration with the request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSpec {
    /// The command line; never empty.
    pub argv: Vec<String>,
    /// The environment, without `HOME` (see [`crate::with_home`]).
    pub env: Vec<String>,
    /// The working directory: absolute and cleaned.
    pub working_dir: String,
    /// The user spec to give [`crate::resolve_user`]; empty is root.
    pub user: String,
    /// The host name.
    pub hostname: String,
    /// The domain name; may be empty.
    pub domainname: String,
    /// Whether the process gets a terminal.
    pub tty: bool,
    /// Whether standard input stays open.
    pub open_stdin: bool,
    /// The signal that asks the container to stop.
    pub stop_signal: Signal,
    /// How long to wait after the stop signal before killing; `None` is "for ever".
    pub stop_timeout: Option<Duration>,
    /// The labels of the image, with the request's over them.
    pub labels: BTreeMap<String, String>,
    /// Exposed ports as `80/tcp`: the image's, the request's, and the container side of each published port.
    pub exposed_ports: BTreeSet<String>,
    /// The paths of the image's volumes, cleaned, for [`crate::mount_plan`].
    pub image_volumes: Vec<String>,
    /// The health check, if there is one.
    pub health: Option<HealthConfig>,
    /// Whether an init process is PID 1 in front of the command.
    pub init: bool,
    /// The out-of-memory score adjustment of the process.
    pub oom_score_adj: i32,
    /// What the security options add up to.
    pub security: Security,
    /// Things that were accepted and need saying, as Docker's warnings do.
    pub notes: Vec<String>,
}

/// Where the engine mounts its init binary in a container that asked for one.
pub const INIT_PATH: &str = "/sbin/docker-init";

impl ProcessSpec {
    /// The command line to execute: `argv`, or with `init` the init binary, `--`, then `argv`, as Docker starts it.
    #[must_use]
    pub fn exec_argv(&self) -> Vec<String> {
        if !self.init {
            return self.argv.clone();
        }
        let head = [INIT_PATH.to_owned(), "--".to_owned()];
        head.into_iter().chain(self.argv.iter().cloned()).collect()
    }
}

/// Merges an image's configuration with a request, by Docker's rules, into the process to start.
///
/// The command line is the entrypoint followed by the command. A request with no entrypoint keeps the image's, and
/// keeps the image's CMD too if it gives no command. A request with an entrypoint drops the image's CMD.
/// `Some([""])` (what `--entrypoint ""` sends) removes the entrypoint and drops the image's CMD; `Some([])` removes
/// it and keeps the image's CMD.
///
/// # Errors
/// `no command specified`, a working directory that is not absolute, an unknown stop signal, a bad environment
/// entry, a sysctl that cannot be set, a bad security option or health check, options that conflict with the
/// network mode, a bad `--add-host` or `--dns` value, or an image for another platform; in Docker's wording.
pub fn resolve(
    image: &ImageConfig,
    request: &ContainerRequest,
    host: &Host,
) -> Result<ProcessSpec, Error> {
    check_platform(image, request)?;
    check_network(request)?;
    let config = &image.config;
    let mut notes = Vec::new();
    let security = parse_security_opts(&request.security_opts, request.privileged)?;
    notes.extend(security.notes.iter().cloned());
    if request.network_mode == NetworkMode::Host && !request.ports.is_empty() {
        notes.push("Published ports are discarded when using host network mode".to_owned());
    }
    let sysctl_host = SysctlHost {
        host_network: request.network_mode == NetworkMode::Host,
        host_ipc: false,
    };
    for name in request.sysctls.keys() {
        check_sysctl(name, sysctl_host)?;
    }
    for extra in &request.extra_hosts {
        parse_extra_host(extra)?;
    }
    check_dns_servers(&request.dns)?;
    let hostname = hostname(request, host);
    let env = merge_env(EnvInputs {
        image: &config.env,
        request: &request.env,
        client: &host.client_env,
        hostname: &hostname,
        tty: request.tty,
    })?;
    let health = resolve_health(
        config.healthcheck.as_ref(),
        request.healthcheck.as_ref(),
        &mut notes,
    )?;
    Ok(ProcessSpec {
        argv: argv(config, request)?,
        env,
        working_dir: working_dir(config, request)?,
        user: request.user.clone().unwrap_or_else(|| config.user.clone()),
        hostname,
        domainname: request.domainname.clone().unwrap_or_default(),
        tty: request.tty,
        open_stdin: request.open_stdin,
        stop_signal: stop_signal(config, request)?,
        stop_timeout: match request.stop_timeout {
            None => Some(Duration::from_secs(10)),
            Some(seconds) => u64::try_from(seconds).ok().map(Duration::from_secs),
        },
        labels: labels(config, request),
        exposed_ports: exposed_ports(config, request)?,
        image_volumes: config.volumes.keys().map(|path| clean_path(path)).collect(),
        health,
        init: request.init.unwrap_or(false),
        oom_score_adj: oom_score_adj(request)?,
        security,
        notes,
    })
}

fn check_platform(image: &ImageConfig, request: &ContainerRequest) -> Result<(), Error> {
    let Some(wanted) = &request.platform else {
        return Ok(());
    };
    let actual = image.platform();
    if image.os.is_empty() || wanted.accepts(&actual) {
        return Ok(());
    }
    Err(Error::invalid(format!(
        "image was found but does not match the specified platform: wanted {wanted}, actual: {actual}"
    )))
}

fn check_network(request: &ContainerRequest) -> Result<(), Error> {
    if !matches!(request.network_mode, NetworkMode::Container(_)) {
        return Ok(());
    }
    let conflicts = [
        (request.hostname.is_some(), "hostname and the network mode"),
        (!request.dns.is_empty(), "dns and the network mode"),
        (
            !request.extra_hosts.is_empty(),
            "custom host-to-IP mapping and the network mode",
        ),
        (
            !request.ports.is_empty(),
            "port publishing and the container type network mode",
        ),
    ];
    match conflicts.iter().find(|(set, _)| *set) {
        Some((_, what)) => Err(Error::invalid(format!("conflicting options: {what}"))),
        None => Ok(()),
    }
}

fn hostname(request: &ContainerRequest, host: &Host) -> String {
    match (&request.hostname, &request.network_mode) {
        (Some(name), _) if !name.is_empty() => name.clone(),
        (_, NetworkMode::Host) if !host.hostname.is_empty() => host.hostname.clone(),
        _ => host.container_id.chars().take(12).collect(),
    }
}

/// Moby's `merge` and `mergeAndVerifyConfig`, for the command line.
fn argv(image: &RuntimeConfig, request: &ContainerRequest) -> Result<Vec<String>, Error> {
    let mut entrypoint = request.entrypoint.clone();
    let mut command = request.command.clone().unwrap_or_default();
    if entrypoint.as_ref().is_none_or(Vec::is_empty) {
        if command.is_empty() {
            command = image.cmd.clone().unwrap_or_default();
        }
        if entrypoint.is_none() {
            entrypoint = image.entrypoint.clone();
        }
    }
    let mut argv = entrypoint.unwrap_or_default();
    if matches!(argv.as_slice(), [only] if only.is_empty()) {
        argv.clear();
    }
    argv.extend(command);
    if argv.is_empty() {
        return Err(Error::invalid("no command specified"));
    }
    Ok(argv)
}

fn working_dir(image: &RuntimeConfig, request: &ContainerRequest) -> Result<String, Error> {
    let dir = match request.working_dir.as_deref() {
        Some(dir) if !dir.is_empty() => dir,
        _ => image.working_dir.as_str(),
    };
    if dir.is_empty() {
        return Ok("/".to_owned());
    }
    if !dir.starts_with('/') {
        return Err(Error::invalid(format!(
            "the working directory '{dir}' is invalid, it needs to be an absolute path"
        )));
    }
    Ok(clean_path(dir))
}

fn stop_signal(image: &RuntimeConfig, request: &ContainerRequest) -> Result<Signal, Error> {
    match request.stop_signal.as_deref() {
        Some(signal) if !signal.is_empty() => parse_signal(signal),
        _ if image.stop_signal.is_empty() => Ok(Signal::TERM),
        _ => parse_signal(&image.stop_signal),
    }
}

fn labels(image: &RuntimeConfig, request: &ContainerRequest) -> BTreeMap<String, String> {
    let mut labels = image.labels.clone();
    labels.extend(request.labels.clone());
    labels
}

fn exposed_ports(
    image: &RuntimeConfig,
    request: &ContainerRequest,
) -> Result<BTreeSet<String>, Error> {
    let mut ports = BTreeSet::new();
    for key in image.exposed_ports.keys() {
        // An image written by hand may leave the protocol out, or name something that is not a port; the image is
        // not the user's mistake to answer for, so what does not parse is kept as it is.
        match parse_expose(key) {
            Ok(keys) => ports.extend(keys),
            Err(_) => drop(ports.insert(key.clone())),
        }
    }
    for port in &request.expose {
        ports.extend(parse_expose(port)?);
    }
    ports.extend(request.ports.iter().map(crate::PortMapping::container_key));
    Ok(ports)
}

fn oom_score_adj(request: &ContainerRequest) -> Result<i32, Error> {
    let value = request.resources.oom_score_adj;
    if (-1000..=1000).contains(&value) {
        Ok(value)
    } else {
        Err(Error::invalid(format!(
            "Invalid value {value}, range for oom score adj is [-1000, 1000]"
        )))
    }
}
