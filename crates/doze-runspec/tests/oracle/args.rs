//! Reads a `docker run` flag list into a `ContainerRequest`, the way the docker CLI fills its API request.

use doze_runspec::{
    ContainerRequest, Device, Error, HealthOverride, Mount, NetworkMode, Propagation,
    parse_port_spec, parse_restart_policy, parse_ulimit,
};

/// `64m`, `1g`, `1048576`, `-1`: bytes.
fn size(text: &str) -> i64 {
    let (digits, unit) = match text.char_indices().find(|(_, c)| c.is_ascii_alphabetic()) {
        Some((at, _)) => text.split_at(at),
        None => (text, ""),
    };
    let scale = match unit.to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1i64 << 30,
        other => panic!("size unit {other}"),
    };
    digits.parse::<i64>().unwrap() * scale
}

/// `7s`, `500us`, `1m30s`: nanoseconds, as Go's `time.ParseDuration` reads them.
fn duration(text: &str) -> i64 {
    let mut total = 0;
    let mut rest = text;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap();
        let (number, tail) = rest.split_at(digits);
        let unit_len = tail
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(tail.len());
        let (unit, tail) = tail.split_at(unit_len);
        let scale: i64 = match unit {
            "ns" => 1,
            "us" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60_000_000_000,
            "h" => 3_600_000_000_000,
            other => panic!("duration unit {other}"),
        };
        total += number.parse::<i64>().unwrap() * scale;
        rest = tail;
    }
    total
}

/// `-v`: `/host:/in[:opts]` is a bind, `name:/in[:opts]` a named volume, `/in` an anonymous one.
fn volume(spec: &str) -> Result<Mount, Error> {
    let parts: Vec<&str> = spec.split(':').collect();
    let (source, target, options) = match parts.as_slice() {
        [target] => (None, *target, ""),
        [source, target] => (Some(*source), *target, ""),
        [source, target, options] => (Some(*source), *target, *options),
        _ => panic!("volume spec {spec}"),
    };
    let (mut read_only, mut nocopy, mut propagation) = (false, false, None);
    for option in options.split(',').filter(|o| !o.is_empty()) {
        match option {
            "ro" => read_only = true,
            "rw" | "z" | "Z" => {}
            "nocopy" => nocopy = true,
            other => propagation = Some(Propagation::parse(other)?),
        }
    }
    Ok(match source {
        Some(source) if source.starts_with('/') => Mount::Bind {
            source: source.to_owned(),
            target: target.to_owned(),
            read_only,
            propagation,
        },
        name => Mount::Volume {
            name: name.map(str::to_owned),
            target: target.to_owned(),
            read_only,
            nocopy,
            subpath: None,
        },
    })
}

/// `--mount type=...,source=...,target=...`.
fn mount(spec: &str) -> Result<Mount, Error> {
    let field = |names: &[&str]| {
        spec.split(',').find_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, "true"));
            names.contains(&key).then(|| value.to_owned())
        })
    };
    let target = field(&["target", "dst", "destination"]).unwrap_or_default();
    let read_only = field(&["readonly", "ro"]).is_some_and(|v| v != "false");
    let source = field(&["source", "src"]);
    Ok(match field(&["type"]).as_deref() {
        Some("bind") => Mount::Bind {
            source: source.unwrap_or_default(),
            target,
            read_only,
            propagation: field(&["bind-propagation"])
                .map(|p| Propagation::parse(&p))
                .transpose()?,
        },
        Some("tmpfs") => Mount::Tmpfs {
            target,
            size_bytes: field(&["tmpfs-size"]).map_or(0, |s| size(&s)),
            mode: field(&["tmpfs-mode"]).map_or(0, |m| u32::from_str_radix(&m, 8).unwrap()),
            read_only,
        },
        _ => Mount::Volume {
            name: source,
            target,
            read_only,
            nocopy: field(&["volume-nocopy"]).is_some_and(|v| v != "false"),
            subpath: field(&["volume-subpath"]),
        },
    })
}

fn device(spec: &str) -> Device {
    let mut parts = spec.split(':').map(str::to_owned);
    Device {
        host_path: parts.next().unwrap_or_default(),
        container_path: parts.next().unwrap_or_default(),
        permissions: parts.next().unwrap_or_default(),
    }
}

/// Flags that take no value.
fn switch(request: &mut ContainerRequest, flag: &str) -> bool {
    match flag {
        "-t" => request.tty = true,
        "-i" => request.open_stdin = true,
        "-d" => {}
        "--init" => request.init = Some(true),
        "--privileged" => request.privileged = true,
        "--read-only" => request.read_only_rootfs = true,
        "--oom-kill-disable" => request.resources.oom_kill_disable = true,
        "--no-healthcheck" => health(request).test = vec!["NONE".to_owned()],
        _ => return false,
    }
    true
}

fn health(request: &mut ContainerRequest) -> &mut HealthOverride {
    request
        .healthcheck
        .get_or_insert_with(HealthOverride::default)
}

fn resource(request: &mut ContainerRequest, flag: &str, value: &str) -> bool {
    let r = &mut request.resources;
    match flag {
        "-m" | "--memory" => r.memory = size(value),
        "--memory-swap" => r.memory_swap = size(value),
        "--memory-reservation" => r.memory_reservation = size(value),
        "--cpus" => r.nano_cpus = (value.parse::<f64>().unwrap() * 1e9).round() as i64,
        "--cpu-shares" => r.cpu_shares = value.parse().unwrap(),
        "--cpuset-cpus" => r.cpuset_cpus = value.to_owned(),
        "--pids-limit" => r.pids_limit = Some(value.parse().unwrap()),
        "--shm-size" => r.shm_size = Some(size(value)),
        "--oom-score-adj" => r.oom_score_adj = value.parse().unwrap(),
        _ => return false,
    }
    true
}

fn health_flag(request: &mut ContainerRequest, flag: &str, value: &str) -> bool {
    let h = health(request);
    match flag {
        "--health-cmd" => h.test = vec!["CMD-SHELL".to_owned(), value.to_owned()],
        "--health-interval" => h.interval = duration(value),
        "--health-timeout" => h.timeout = duration(value),
        "--health-start-period" => h.start_period = duration(value),
        "--health-start-interval" => h.start_interval = duration(value),
        "--health-retries" => h.retries = value.parse().unwrap(),
        _ => {
            if request.healthcheck == Some(HealthOverride::default()) {
                request.healthcheck = None;
            }
            return false;
        }
    }
    true
}

fn list_flag(request: &mut ContainerRequest, flag: &str, value: &str) -> Result<bool, Error> {
    let own = value.to_owned();
    match flag {
        "-e" | "--env" => request.env.push(own),
        "--cap-add" => request.cap_add.push(own),
        "--cap-drop" => request.cap_drop.push(own),
        "--security-opt" => request.security_opts.push(own),
        "--group-add" => request.group_add.push(own),
        "--add-host" => request.extra_hosts.push(own),
        "--dns" => request.dns.push(own),
        "--dns-search" => request.dns_search.push(own),
        "--dns-opt" | "--dns-option" => request.dns_options.push(own),
        "--expose" => request.expose.push(own),
        "--ulimit" => request.ulimits.push(parse_ulimit(value)?),
        "-p" | "--publish" => request.ports.extend(parse_port_spec(value)?),
        "-v" | "--volume" => request.mounts.push(volume(value)?),
        "--mount" => request.mounts.push(mount(value)?),
        "--device" => request.devices.push(device(value)),
        "--tmpfs" => {
            let (path, options) = value.split_once(':').unwrap_or((value, ""));
            request.tmpfs.insert(path.to_owned(), options.to_owned());
        }
        "--sysctl" => {
            let (name, setting) = value.split_once('=').unwrap();
            request.sysctls.insert(name.to_owned(), setting.to_owned());
        }
        "-l" | "--label" => {
            let (key, label) = value.split_once('=').unwrap_or((value, ""));
            request.labels.insert(key.to_owned(), label.to_owned());
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn single_flag(request: &mut ContainerRequest, flag: &str, value: &str) -> Result<bool, Error> {
    let own = Some(value.to_owned());
    match flag {
        // What the CLI sends for `--entrypoint ""` is a list holding one empty string.
        "--entrypoint" => request.entrypoint = Some(vec![value.to_owned()]),
        "-u" | "--user" => request.user = own,
        "-w" | "--workdir" => request.working_dir = own,
        "-h" | "--hostname" => request.hostname = own,
        "--domainname" => request.domainname = own,
        "--stop-signal" => request.stop_signal = own,
        "--stop-timeout" => request.stop_timeout = Some(value.parse().unwrap()),
        "--network" | "--net" => request.network_mode = NetworkMode::parse(value),
        "--restart" => request.restart = parse_restart_policy(value)?,
        "--platform" => request.platform = Some(value.parse().unwrap()),
        _ => return Ok(false),
    }
    Ok(true)
}

/// The request for a recorded case: its flags, then its command.
///
/// # Errors
/// What the docker CLI itself refuses before it asks the engine (a bad `-p`, `--ulimit` or `--restart`).
pub(crate) fn request(flags: &[String], command: &[String]) -> Result<ContainerRequest, Error> {
    let mut request = ContainerRequest::default();
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        if switch(&mut request, flag) {
            continue;
        }
        let value = flags
            .next()
            .unwrap_or_else(|| panic!("{flag} needs a value"));
        let known = resource(&mut request, flag, value)
            || health_flag(&mut request, flag, value)
            || list_flag(&mut request, flag, value)?
            || single_flag(&mut request, flag, value)?;
        assert!(known, "the oracle's flag reader does not know {flag}");
    }
    if !command.is_empty() {
        request.command = Some(command.to_vec());
    }
    Ok(request)
}
