//! What a `container` block asks the engine for: its name, its image, its request, its volumes, and a fingerprint
//! of all of it, so a container made from an older block is made again.

use doze_config::model::{Container, Probe, Transport};
use doze_config::{Config, Instance};
use doze_runspec::{ContainerRequest, HostPort, Mount, PortMapping, Protocol};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The label naming the block a container was made from.
pub use doze_containers_proto::labels::BLOCK as BLOCK_LABEL;
/// The label naming the stack a container (or volume) belongs to: the protocol's, which the engine reads.
pub use doze_containers_proto::labels::STACK as STACK_LABEL;
/// The label holding the fingerprint of what it was made from.
pub const SPEC_LABEL: &str = "dev.doze.spec";
/// The engine's label for trusting the doze root (doze-containers `engine/names.rs`).
pub use doze_containers_proto::labels::CA as TRUST_LABEL;
/// The label holding the port the stack serves the container on (its block's `port`): where a person reaches it on
/// this machine with the stack's names off (`localhost:8025`), and the port at its name for a database
/// (docs/containers/addresses.md). Left out of the fingerprint: adding it makes nothing again.
pub(crate) use doze_containers_proto::labels::PORT as PORT_LABEL;

/// One container as the engine is asked for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub stack: String,
    /// The block's name.
    pub block: String,
    /// `<stack>-<block>`: what `docker ps` shows.
    pub container: String,
    pub image: String,
    /// The port in the container doze fronts; `None`: none.
    pub port: Option<u16>,
    /// Everything but the published port, which is picked when it is made.
    pub request: ContainerRequest,
    /// The engine's volumes it mounts, by their full name (`<stack>-<block>-<name>`).
    pub volumes: Vec<String>,
    pub ready: Option<Probe>,
    pub ready_timeout: Duration,
    /// What its port carries (`protocol`): the port is published for each.
    pub protocol: Transport,
    /// Of its volumes, those another block of the stack spells the same (`a-b` with `c`, `a` with `b-c`), with that
    /// block: their name does not say whose they are (`reset.rs`).
    pub(super) rivals: BTreeMap<String, String>,
    /// The note that a reset of it is under way (`crate::admin::resetting_note`): while it is there nothing is made
    /// or started for the block.
    pub(super) resetting: PathBuf,
}

impl Want {
    pub fn new(cfg: &Config, i: &Instance, c: &Container) -> Want {
        let stack = cfg.stack();
        let container = format!("{stack}-{}", label(&i.name));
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
        let request = ContainerRequest {
            command: c.command.clone(),
            entrypoint: c.entrypoint.clone(),
            env: env(c),
            user: (!c.user.is_empty()).then(|| c.user.clone()),
            working_dir: (!c.workdir.is_empty()).then(|| c.workdir.clone()),
            labels: labels(&stack, &i.name, c.trust_doze_ca, i.port),
            mounts,
            platform: c.platform.parse().ok(),
            init: Some(c.init),
            ..ContainerRequest::default()
        };
        Want {
            rivals: rivals(cfg, &stack, i, &volumes),
            resetting: crate::admin::resetting_note(Path::new(&cfg.cluster_dir(&i.name))),
            stack,
            block: i.name.clone(),
            container,
            image: c.image.clone(),
            port: (c.port > 0).then_some(c.port),
            request,
            volumes,
            ready: c.ready.clone(),
            ready_timeout: c.ready_timeout,
            protocol: i.protocol,
        }
    }

    /// A hash of what it is made from: the image and the request (its own label and the port label left out).
    pub fn fingerprint(&self) -> String {
        let mut r = self.request.clone();
        r.labels.remove(SPEC_LABEL);
        r.labels.remove(PORT_LABEL);
        let mut h = Sha256::new();
        h.update(format!("{}\n{:?}\n{r:?}", self.image, self.port));
        // Only a port that carries UDP says so, so a TCP container's fingerprint is what it was before UDP.
        if self.protocol.udp() {
            h.update(format!("\n{}", self.protocol.word()));
        }
        hex::encode(h.finalize())
            .get(..16)
            .unwrap_or_default()
            .to_owned()
    }

    /// The request to create it with, its port published on 127.0.0.1 at `private`.
    pub fn request(&self, private: Option<u16>) -> ContainerRequest {
        let mut r = self.request.clone();
        r.labels.insert(SPEC_LABEL.into(), self.fingerprint());
        if let (Some(inside), Some(host)) = (self.port, private) {
            let carried = [
                (self.protocol.tcp(), Protocol::Tcp),
                (self.protocol.udp(), Protocol::Udp),
            ];
            r.ports = carried
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, protocol)| PortMapping {
                    host_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
                    host_port: HostPort::Fixed(host),
                    container_port: inside,
                    protocol,
                })
                .collect();
        }
        r
    }
}

/// The engine's names of a block's volumes: `<stack>-<block>-<name>`.
fn volume_names(stack: &str, i: &Instance, c: &Container) -> Vec<String> {
    c.volumes
        .iter()
        .map(|v| format!("{stack}-{}-{}", label(&i.name), v.name))
        .collect()
}

/// Of `volumes`, those another container block of the stack names too, with that block.
fn rivals(cfg: &Config, stack: &str, i: &Instance, volumes: &[String]) -> BTreeMap<String, String> {
    let others = cfg.instances.iter().filter(|o| o.name != i.name);
    others
        .filter_map(|o| Some((o, o.container()?)))
        .flat_map(|(o, c)| {
            volume_names(stack, o, c)
                .into_iter()
                .map(|v| (v, o.name.clone()))
        })
        .filter(|(v, _)| volumes.contains(v))
        .collect()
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
