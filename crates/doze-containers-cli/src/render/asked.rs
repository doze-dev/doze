//! `inspect`'s `request`: what a container was made with, in the format every other document has: camelCase, a unit in the
//! name of what has one, Docker's own words for a network, a restart policy and a kind of mount, and nothing for what was
//! not asked for.

use doze_runspec::{
    ContainerRequest, Device, HealthOverride, HostPort, Mount, NetworkMode, PortMapping, Resources,
    RestartPolicy, Ulimit,
};
use serde_json::{Map, Value, json};

/// Nanoseconds in a millisecond.
const MS: i64 = 1_000_000;

/// The request as a document.
pub(super) fn doc(request: &ContainerRequest) -> Value {
    let mut out = Map::new();
    for part in [process(request), rights(request), network(request)] {
        out.extend(part);
    }
    out.extend(limits(&request.resources));
    out.insert("restart".into(), restart(request.restart).into());
    out.insert("mounts".into(), request.mounts.iter().map(mount).collect());
    out.insert("tmpfs".into(), json!(request.tmpfs));
    out.insert(
        "healthCheck".into(),
        request.healthcheck.as_ref().map_or(Value::Null, health),
    );
    pruned(Value::Object(out))
}

type Part = Map<String, Value>;

fn part(v: Value) -> Part {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn process(r: &ContainerRequest) -> Part {
    part(json!({
        "command": r.command,
        "entrypoint": r.entrypoint,
        "env": r.env,
        "workingDir": r.working_dir,
        "hostname": r.hostname,
        "domainName": r.domainname,
        "tty": r.tty,
        "stdin": r.open_stdin,
        "labels": r.labels,
        "stopSignal": r.stop_signal,
        "stopTimeoutMs": r.stop_timeout.map(|s| s.saturating_mul(1000)),
        "init": r.init,
        "platform": r.platform.as_ref().map(ToString::to_string),
    }))
}

fn rights(r: &ContainerRequest) -> Part {
    let limit = |u: &Ulimit| json!({"name": u.name, "soft": u.soft, "hard": u.hard});
    let device = |d: &Device| json!({"host": d.host_path, "container": d.container_path, "permissions": d.permissions});
    part(json!({
        "user": r.user,
        "groups": r.group_add,
        "privileged": r.privileged,
        "readOnly": r.read_only_rootfs,
        "capAdd": r.cap_add,
        "capDrop": r.cap_drop,
        "securityOptions": r.security_opts,
        "sysctls": r.sysctls,
        "ulimits": r.ulimits.iter().map(limit).collect::<Vec<_>>(),
        "devices": r.devices.iter().map(device).collect::<Vec<_>>(),
    }))
}

fn network(r: &ContainerRequest) -> Part {
    let mode = match &r.network_mode {
        NetworkMode::Bridge => "bridge".to_owned(),
        NetworkMode::Host => "host".to_owned(),
        NetworkMode::None => "none".to_owned(),
        NetworkMode::Container(of) => format!("container:{of}"),
        NetworkMode::Named(name) => name.clone(),
    };
    part(json!({
        "network": mode,
        "moreNetworks": r.extra_networks,
        "networkAliases": r.network_aliases,
        "ipv4": r.ipv4_address,
        "ipv6": r.ipv6_address,
        "macAddress": r.mac_address,
        "links": r.links,
        "ports": r.ports.iter().map(port).collect::<Vec<_>>(),
        "expose": r.expose,
        "extraHosts": r.extra_hosts,
        "dns": r.dns,
        "dnsSearch": r.dns_search,
        "dnsOptions": r.dns_options,
    }))
}

/// As `published` has them; `host` is absent where the engine picks one, and `hostTo` ends a range.
fn port(p: &PortMapping) -> Value {
    let (host, to) = match p.host_port {
        HostPort::Any => (None, None),
        HostPort::Fixed(n) => (Some(n), None),
        HostPort::Range(from, to) => (Some(from), Some(to)),
    };
    json!({
        "hostIp": p.host_ip,
        "host": host,
        "hostTo": to,
        "container": p.container_port,
        "proto": p.protocol.as_str(),
    })
}

fn limits(r: &Resources) -> Part {
    let Resources {
        memory,
        memory_swap,
        memory_reservation,
        nano_cpus,
        cpu_shares,
        cpuset_cpus,
        pids_limit,
        shm_size,
        oom_score_adj,
        oom_kill_disable,
    } = r;
    part(json!({
        "memoryBytes": memory,
        "memorySwapBytes": memory_swap,
        "memoryReservationBytes": memory_reservation,
        "milliCpus": nano_cpus / MS,
        "cpuShares": cpu_shares,
        "cpuset": cpuset_cpus,
        "pidsLimit": pids_limit,
        "shmBytes": shm_size,
        "oomScoreAdj": oom_score_adj,
        "oomKillDisable": oom_kill_disable,
    }))
}

fn restart(policy: RestartPolicy) -> String {
    match policy {
        RestartPolicy::No => "no".to_owned(),
        RestartPolicy::Always => "always".to_owned(),
        RestartPolicy::UnlessStopped => "unless-stopped".to_owned(),
        RestartPolicy::OnFailure { max_retries: 0 } => "on-failure".to_owned(),
        RestartPolicy::OnFailure { max_retries } => format!("on-failure:{max_retries}"),
    }
}

/// `source` is a folder of this machine for a bind, and a volume's name (absent for one with none).
fn mount(m: &Mount) -> Value {
    let mut out = match m {
        Mount::Bind {
            source,
            target: _,
            read_only,
            propagation,
        } => json!({
            "source": source,
            "readOnly": read_only,
            "propagation": propagation.map(doze_runspec::Propagation::as_str),
        }),
        Mount::Volume {
            name,
            target: _,
            read_only,
            nocopy,
            subpath,
        } => json!({
            "source": name,
            "readOnly": read_only,
            "noCopy": nocopy,
            "subpath": subpath,
        }),
        Mount::Tmpfs {
            target: _,
            size_bytes,
            mode,
            read_only,
        } => json!({
            "sizeBytes": size_bytes,
            "mode": (*mode != 0).then(|| format!("{mode:o}")),
            "readOnly": read_only,
        }),
    };
    if let Value::Object(o) = &mut out {
        o.insert("type".into(), m.kind().into());
        o.insert("target".into(), m.target().into());
    }
    out
}

fn health(h: &HealthOverride) -> Value {
    json!({
        "test": h.test,
        "intervalMs": h.interval / MS,
        "timeoutMs": h.timeout / MS,
        "startPeriodMs": h.start_period / MS,
        "startIntervalMs": h.start_interval / MS,
        "retries": h.retries,
    })
}

/// Maps from what a person named to what they said of it.
const WHOLE: [&str; 3] = ["labels", "sysctls", "tmpfs"];

/// What was not set left out: absent rather than `null`, false, zero or empty.
fn pruned(v: Value) -> Value {
    match v {
        Value::Object(mut m) => {
            m.retain(|k, v| {
                // A label's value is a person's, and may be empty.
                if !WHOLE.contains(&k.as_str()) {
                    *v = pruned(v.take());
                }
                match v {
                    Value::Null => false,
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_f64() != Some(0.0),
                    Value::String(s) => !s.is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                }
            });
            Value::Object(m)
        }
        Value::Array(a) => Value::Array(a.into_iter().map(pruned).collect()),
        other => other,
    }
}

#[cfg(test)]
#[path = "asked_tests.rs"]
mod tests;
