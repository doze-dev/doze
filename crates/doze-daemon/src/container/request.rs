//! What a `container` block asks the engine for: its name, its image, its request, its volumes, and a fingerprint
//! of all of it, so a container made from an older block is made again.

use doze_config::model::{Container, Probe, Transport};
use doze_config::{Config, Instance};
use doze_containers_proto::shared;
use doze_order::{Keyed, Order};
use doze_runspec::{ContainerRequest, HostPort, Mount, PortMapping, Protocol};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

/// The label naming the block a container was made from.
pub use doze_containers_proto::labels::BLOCK as BLOCK_LABEL;
/// The label naming the stack a container (or volume) belongs to: the protocol's, which the engine reads.
pub use doze_containers_proto::labels::STACK as STACK_LABEL;
/// The label holding the fingerprint of what it was made from.
pub const SPEC_LABEL: &str = "dev.doze.spec";
/// The label naming the unnamed volumes a container took over from the one before it (`kept.rs`).
pub(super) const KEPT_LABEL: &str = "dev.doze.kept";
use doze_containers_proto::control::{READY_WITHIN_MOST_MS, ReadyAsk, ReadyProbe};
/// The engine's label for trusting the doze root (doze-containers `engine/names.rs`).
pub use doze_containers_proto::labels::CA as TRUST_LABEL;
/// The label holding the port the stack serves the container on (its block's `port`): where a person reaches it on
/// this machine with the stack's names off (`localhost:8025`), and the port at its name for a database
/// (docs/addresses.md). Left out of the fingerprint: adding it makes nothing again.
pub(crate) use doze_containers_proto::labels::PORT as PORT_LABEL;

/// A port of the container beside its main one (doze.hcl `port "web"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beside {
    pub name: String,
    /// The port in the container.
    pub inside: u16,
    pub protocol: Transport,
}

/// Where the engine publishes a container's ports on 127.0.0.1: private, for the front alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Private {
    pub main: Option<u16>,
    /// Those beside it, by name.
    pub beside: BTreeMap<String, u16>,
}

#[cfg(all(test, unix))]
impl Private {
    /// One with a main port alone.
    pub(super) fn at(main: u16) -> Private {
        Private {
            main: Some(main),
            ..Private::default()
        }
    }
}

/// One container as the engine is asked for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub stack: String,
    /// The block's name.
    pub block: String,
    /// `<stack>-<block>`, or `shared.<name>` of one that projects share: what `docker ps` shows.
    pub container: String,
    pub image: String,
    /// The port in the container doze fronts; `None`: none.
    pub port: Option<u16>,
    /// Its other ports, each by its name.
    pub beside: Vec<Beside>,
    /// Everything but the published ports, which are picked when it is made.
    pub request: ContainerRequest,
    /// The engine's volumes it mounts, by their full name (`volume_of`).
    pub volumes: Vec<String>,
    /// The folders of this machine it mounts that are made when they are not there.
    pub(super) creates: Vec<String>,
    pub ready: Option<Probe>,
    /// `None`: the engine's own default.
    pub ready_timeout: Option<Duration>,
    /// What its port carries (`protocol`): the port is published for each.
    pub protocol: Transport,
    /// The volumes the stack's other blocks name, each with its block. Two blocks can spell one name (`a-b` with `c`, `a`
    /// with `b-c`), and then it does not say whose it is (`reset.rs`).
    pub(super) others: BTreeMap<String, String>,
}

/// The name of the container of `block` in the stack `stack`.
pub fn name_of(stack: &str, block: &str) -> String {
    match is_shared(stack) {
        true => shared::container(&label(block)),
        false => format!("{stack}-{}", label(block)),
    }
}

/// The name of the volume `volume` of `block` in the stack `stack`; with none, what all of the block's begin with.
pub(crate) fn volume_of(stack: &str, block: &str, volume: &str) -> String {
    match is_shared(stack) {
        true => shared::volume(&label(block), volume),
        false => format!("{stack}-{}-{volume}", label(block)),
    }
}

/// No project's stack may have that name.
pub(super) fn is_shared(stack: &str) -> bool {
    stack == doze_projects::shared::NAME
}

impl Want {
    /// [`Self::new`] for who starts nothing: without what an `env_file` that is a pipe gives. Opening one waits for who writes
    /// to it, and takes what is meant for the start.
    pub(crate) fn to_look(cfg: &Config, i: &Instance, c: &Container) -> Want {
        let mut c = c.clone();
        if is_pipe(&c) {
            c.env_file.clear();
        }
        Want::new(cfg, i, &c)
    }

    pub fn new(cfg: &Config, i: &Instance, c: &Container) -> Want {
        let stack = cfg.stack();
        let container = name_of(&stack, &i.name);
        let volumes = volume_names(&stack, i, c);
        let mut mounts: Vec<Mount> = c
            .volumes
            .iter()
            .zip(&volumes)
            .map(|(v, name)| Mount::Volume {
                name: Some(name.clone()),
                target: v.path.clone(),
                read_only: v.read_only,
                nocopy: false,
                subpath: None,
            })
            .collect();
        mounts.extend(c.mounts.iter().map(|m| Mount::Bind {
            source: m.source.clone(),
            target: m.path.clone(),
            read_only: m.read_only,
            propagation: None,
        }));
        let labels = labels(&stack, &i.name, c.trust_doze_ca, i.port);
        let request = ContainerRequest {
            command: c.command.clone(),
            entrypoint: c.entrypoint.clone(),
            env: env(c),
            user: (!c.user.is_empty()).then(|| c.user.clone()),
            working_dir: (!c.workdir.is_empty()).then(|| c.workdir.clone()),
            labels,
            mounts,
            platform: c.platform.parse().ok(),
            init: Some(c.init),
            stop_timeout: c
                .stop_timeout
                .and_then(|t| i64::try_from(t.as_millis().div_ceil(1000)).ok()),
            ..ContainerRequest::default()
        };
        Want {
            others: others(cfg, &stack, i),
            creates: c
                .mounts
                .iter()
                .filter(|m| m.create)
                .map(|m| m.source.clone())
                .collect(),
            stack,
            block: i.name.clone(),
            container,
            image: c.image.clone(),
            port: (c.port > 0).then_some(c.port),
            beside: beside(i),
            request,
            volumes,
            ready: c.ready.clone(),
            ready_timeout: c.ready_timeout,
            protocol: i.protocol,
        }
    }

    /// A hash of what it is made from: the image and the request (its own label and the port label left out). How it is
    /// judged ready is no part of it ([`Want::judged`]).
    pub fn fingerprint(&self) -> String {
        let mut r = self.request.clone();
        r.labels.remove(SPEC_LABEL);
        r.labels.remove(PORT_LABEL);
        let mut h = Sha256::new();
        h.update(format!(
            "{}\n{:?}\n{}",
            self.image,
            self.port,
            written_out(&r)
        ));
        // Only a port that carries UDP says so, so a TCP container's fingerprint is what it was before UDP.
        if self.protocol.udp() {
            h.update(format!("\n{}", self.protocol.word()));
        }
        // And the ports beside the main one, for the same reason. In what order they are written is nothing to it.
        let mut beside: Vec<&Beside> = self.beside.iter().collect();
        beside.order_by_key(|b| (b.inside, b.protocol.word()));
        for b in beside {
            h.update(format!("\n{}/{}", b.inside, b.protocol.word()));
        }
        hex::encode(h.finalize())
            .get(..16)
            .unwrap_or_default()
            .to_owned()
    }

    /// How the containers engine, which owns whether it is ready, is to judge it: the block's `ready` and
    /// `ready_timeout`, said each time it is waited for (`ready.rs`) and never in what it is made from, so an edit of
    /// either is heard at the next wake and makes nothing again. What the block leaves out is the engine's default. Of one
    /// with `port` blocks the main port decides (`main_port.rs`), and `ready = tcp()` says no more than that.
    pub fn judged(&self) -> ReadyAsk {
        let plain = |kind: &str| kind == "tcp" && !self.beside.is_empty();
        let said = self.ready.as_ref().filter(|p| !plain(&p.kind));
        let probe = said.map(|p| match p.kind.as_str() {
            "http" => ReadyProbe::Http {
                // With one port the engine finds it.
                port: self.port.filter(|_| !self.beside.is_empty()),
                path: p.arg.clone(),
            },
            "log" => ReadyProbe::Log(p.arg.clone()),
            "exec" => ReadyProbe::Exec(vec!["/bin/sh".into(), "-c".into(), p.arg.clone()]),
            _ => ReadyProbe::Port,
        });
        ReadyAsk {
            probe: probe.map(|p| p.label()),
            within_ms: self.ready_timeout.map(|t| {
                u64::try_from(t.as_millis())
                    .unwrap_or(READY_WITHIN_MOST_MS)
                    .clamp(1, READY_WITHIN_MOST_MS)
            }),
        }
    }

    /// The ports it publishes: the one inside, what it carries and where `private` has it.
    fn published(&self, private: &Private) -> Vec<(u16, Transport, u16)> {
        let main = self.port.zip(private.main);
        let main = main.map(|(inside, at)| (inside, self.protocol, at));
        let beside = self.beside.iter().filter_map(|b| {
            let at = private.beside.get(&b.name)?;
            Some((b.inside, b.protocol, *at))
        });
        main.into_iter().chain(beside).collect()
    }

    /// The request to create it with, its ports published on 127.0.0.1 at `private`, with the unnamed volumes `kept` of the
    /// one before it.
    pub fn request(&self, private: &Private, kept: &[Mount]) -> ContainerRequest {
        let mut r = self.request.clone();
        r.labels.insert(SPEC_LABEL.into(), self.fingerprint());
        if !kept.is_empty() {
            let names: Vec<&str> = super::kept::named(kept).collect();
            r.labels.insert(KEPT_LABEL.into(), names.join(","));
            r.mounts.extend(kept.iter().cloned());
        }
        for (container_port, carries, host) in self.published(private) {
            let carried = [
                (carries.tcp(), Protocol::Tcp),
                (carries.udp(), Protocol::Udp),
            ];
            let mapped = carried.into_iter().filter(|(on, _)| *on);
            r.ports.extend(mapped.map(|(_, protocol)| PortMapping {
                host_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
                host_port: HostPort::Fixed(host),
                container_port,
                protocol,
            }));
        }
        r
    }
}

fn beside(i: &Instance) -> Vec<Beside> {
    let each = i.ports.iter();
    each.map(|p| Beside {
        name: p.name.clone(),
        inside: p.inside,
        protocol: p.protocol,
    })
    .collect()
}

/// The engine's names of a block's volumes.
fn volume_names(stack: &str, i: &Instance, c: &Container) -> Vec<String> {
    c.volumes
        .iter()
        .map(|v| volume_of(stack, &i.name, &v.name))
        .collect()
}

/// What a block sets of the request `r`, as the first doze with a fingerprint wrote it. It is in the label of every container
/// there is: another writing would make each of them again, and what one wrote outside its volumes goes with that.
pub(super) fn written_out(r: &ContainerRequest) -> String {
    let platform = r.platform.as_ref().map_or_else(
        || "None".to_owned(),
        |p| {
            format!(
                "Some(Platform {{ os: {:?}, arch: {:?}, variant: {:?} }})",
                p.os, p.arch, p.variant
            )
        },
    );
    let mounts: Vec<String> = r.mounts.iter().map(mount_written_out).collect();
    format!(
        "ContainerRequest {{ command: {:?}, entrypoint: {:?}, env: {:?}, user: {:?}, group_add: [], working_dir: {:?}, \
         hostname: None, domainname: None, tty: false, open_stdin: false, labels: {:?}, stop_signal: None, \
         stop_timeout: {:?}, init: {:?}, privileged: false, read_only_rootfs: false, cap_add: [], cap_drop: [], \
         security_opts: [], sysctls: {{}}, ulimits: [], resources: Resources {{ memory: 0, memory_swap: 0, \
         memory_reservation: 0, nano_cpus: 0, cpu_shares: 0, cpuset_cpus: \"\", pids_limit: None, shm_size: None, \
         oom_score_adj: 0, oom_kill_disable: false }}, mounts: [{}], tmpfs: {{}}, devices: [], extra_hosts: [], dns: [], \
         dns_search: [], dns_options: [], network_mode: Bridge, ports: [], expose: [], restart: No, healthcheck: None, \
         platform: {platform}, extra_networks: [], network_aliases: [], ipv4_address: None, ipv6_address: None, \
         mac_address: None, links: [] }}",
        r.command,
        r.entrypoint,
        r.env,
        r.user,
        r.working_dir,
        r.labels,
        r.stop_timeout,
        r.init,
        mounts.join(", ")
    )
}

fn mount_written_out(m: &Mount) -> String {
    match m {
        Mount::Volume {
            name,
            target,
            read_only,
            ..
        } => format!(
            "Volume {{ name: {name:?}, target: {target:?}, read_only: {read_only}, nocopy: false, subpath: None }}"
        ),
        Mount::Bind {
            source,
            target,
            read_only,
            ..
        } => format!(
            "Bind {{ source: {source:?}, target: {target:?}, read_only: {read_only}, propagation: None }}"
        ),
        // No block makes one.
        other => format!("{other:?}"),
    }
}

/// The volumes the stack's other container blocks name, each with its block.
fn others(cfg: &Config, stack: &str, i: &Instance) -> BTreeMap<String, String> {
    let others = cfg.instances.iter().filter(|o| o.name != i.name);
    others
        .filter_map(|o| Some((o, o.container()?)))
        .flat_map(|(o, c)| {
            volume_names(stack, o, c)
                .into_iter()
                .map(|v| (v, o.name.clone()))
        })
        .keyed()
}

/// Whether its `env_file` is there and is no file.
pub(super) fn is_pipe(c: &Container) -> bool {
    !c.env_file.is_empty() && std::fs::metadata(&c.env_file).is_ok_and(|m| !m.is_file())
}

/// `env_file`'s variables, then the block's `env` over them, as `KEY=VALUE`.
fn env(c: &Container) -> Vec<String> {
    let mut all: BTreeMap<String, String> = if c.env_file.is_empty() {
        BTreeMap::new()
    } else {
        doze_engine::process::parse_env_file(std::path::Path::new(&c.env_file))
    };
    all.extend(c.env.clone());
    all.into_iter().map(|(k, v)| format!("{k}={v}")).collect()
}

fn labels(stack: &str, block: &str, trust: bool, port: u16) -> BTreeMap<String, String> {
    let mut l = BTreeMap::from([
        (STACK_LABEL.to_owned(), stack.to_owned()),
        (BLOCK_LABEL.to_owned(), block.to_owned()),
    ]);
    if trust {
        l.insert(TRUST_LABEL.to_owned(), "true".to_owned());
    }
    if port > 0 {
        l.insert(PORT_LABEL.to_owned(), port.to_string());
    }
    l
}

/// A block's name as part of a container's name (`[a-zA-Z0-9][a-zA-Z0-9_.-]*`): a stamp's `x_1` stays, anything
/// else becomes `-`.
fn label(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;
