//! A running container against the crate: the process, its identity, the generated files and the stored config.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use doze_runspec::{
    Capability, DnsOverrides, HealthOverride, HostPort, HostsInputs, NetworkMode, Seccomp,
    hostname_file, hosts_file, parse_signal, resolv_conf_file, resolve_health,
};
use serde_json::Value;

use super::{Context, Ours, Report, strings, text};

pub(crate) fn compare(case: &Value, context: &Context, ours: &Ours, report: &mut Report) {
    process(case, ours, report);
    identity(case, ours, report);
    files(case, context, ours, report);
    config(case, ours, report);
    ports_and_health(case, ours, report);
    warnings(case, ours, report);
}

fn process(case: &Value, ours: &Ours, report: &mut Report) {
    let (inspect, probe) = (&case["inspect"], &case["probe"]);
    let mut started = vec![text(&inspect["Path"]).to_owned()];
    started.extend(strings(&inspect["Args"]));
    report.same("argv", &started, &ours.spec.argv);
    if case["pid1"] == "same" {
        report.same(
            "pid1.cmdline",
            &strings(&probe["cmdline"]),
            &ours.spec.exec_argv(),
        );
    }
    if text(&case["name"]) == "init" {
        report.same(
            "pid1.cmdline",
            &strings(&probe["cmdline"]),
            &ours.spec.exec_argv(),
        );
    }
    if case["pid1"] == "same" {
        report.same("env", &strings(&probe["environ"]), &ours.env);
    } else {
        // PID 1 is what a shell or an entrypoint script became; what the shell itself adds is put aside, and the
        // order is its own.
        let settled = |env: Vec<String>| -> BTreeSet<String> {
            let own = |e: &String| {
                ["PWD=", "SHLVL=", "OLDPWD=", "_="]
                    .iter()
                    .any(|p| e.starts_with(p))
            };
            env.into_iter().filter(|e| !own(e)).collect()
        };
        report.same(
            "env.as_a_set",
            &settled(strings(&probe["environ"])),
            &settled(ours.env.clone()),
        );
    }
    report.same("cwd", text(&probe["cwd"]), ours.spec.working_dir.as_str());
    report.same(
        "oom_score_adj",
        text(&probe["oom_score_adj"]),
        ours.spec.oom_score_adj.to_string().as_str(),
    );
    report.same(
        "init",
        &inspect["HostConfig"]["Init"].as_bool().unwrap_or(false),
        &ours.spec.init,
    );
}

fn mask(caps: &[Capability]) -> String {
    let bits = caps
        .iter()
        .fold(0u64, |bits, cap| bits | (1 << cap.number()));
    format!("{bits:016x}")
}

fn identity(case: &Value, ours: &Ours, report: &mut Report) {
    let probe = &case["probe"];
    report.same(
        "user.uid",
        text(&probe["uid"]),
        ours.user.uid.to_string().as_str(),
    );
    report.same(
        "user.gid",
        text(&probe["gid"]),
        ours.user.gid.to_string().as_str(),
    );
    // The kernel keeps the group list sorted; what was asked for is compared as a set.
    let groups = |list: Vec<String>| list.into_iter().collect::<BTreeSet<_>>();
    let our_groups = ours
        .user
        .additional_gids
        .iter()
        .map(u32::to_string)
        .collect();
    report.same(
        "user.groups",
        &groups(strings(&probe["groups"])),
        &groups(our_groups),
    );
    let sets = [
        ("CapInh", &ours.caps.inheritable),
        ("CapPrm", &ours.caps.permitted),
        ("CapEff", &ours.caps.effective),
        ("CapBnd", &ours.caps.bounding),
        ("CapAmb", &ours.caps.ambient),
    ];
    for (name, set) in sets {
        report.same(
            &format!("caps.{name}"),
            text(&probe["caps"][name]),
            mask(set).as_str(),
        );
    }
    let nnp = if ours.spec.security.no_new_privileges {
        "1"
    } else {
        "0"
    };
    report.same("no_new_privs", text(&probe["no_new_privs"]), nnp);
    let seccomp = match ours.spec.security.seccomp {
        Seccomp::Default => "2",
        Seccomp::Unconfined => "0",
    };
    report.same("seccomp", text(&probe["seccomp"]), seccomp);
}

/// A resolv.conf less its comments and blank lines: Moby's header and trailer are not reproduced.
fn directives(file: &str) -> Vec<String> {
    file.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

fn files(case: &Value, context: &Context, ours: &Ours, report: &mut Report) {
    let (probe, engine) = (&case["probe"], &context.engine);
    let hostname = String::from_utf8(hostname_file(&ours.spec.hostname)).unwrap();
    report.same(
        "etc.hostname",
        text(&probe["etc_hostname"]),
        hostname.as_str(),
    );
    let names = strings(&probe["kernel_names"]);
    report.same(
        "kernel.hostname",
        names[0].as_str(),
        ours.spec.hostname.as_str(),
    );
    let domain = match ours.request.sysctls.get("kernel.domainname") {
        Some(set) => set.as_str(),
        None if ours.spec.domainname.is_empty() => "(none)",
        None => &ours.spec.domainname,
    };
    report.same("kernel.domainname", names[1].as_str(), domain);
    let seen_resolv = directives(text(&probe["etc_resolv_conf"]));
    if ours.request.network_mode == NetworkMode::Host {
        // On the host network the engine hands over its host's own files; there is nothing to generate.
        let host_hosts = text(&engine["host_etc_hosts"]);
        report.same(
            "etc.hosts.is_the_hosts",
            text(&probe["etc_hosts"]),
            host_hosts,
        );
        let host_resolv = directives(text(&engine["host_resolv_conf"]));
        report.same("etc.resolv_conf.is_the_hosts", &seen_resolv, &host_resolv);
        return;
    }
    let hosts = String::from_utf8(generated_hosts(case, context, ours)).unwrap();
    report.same("etc.hosts", text(&probe["etc_hosts"]), hosts.as_str());
    let dns = DnsOverrides {
        servers: &ours.request.dns,
        search: &ours.request.dns_search,
        options: &ours.request.dns_options,
    };
    let host_file = text(&engine["host_resolv_conf"]).as_bytes();
    let resolv = String::from_utf8(resolv_conf_file(host_file, dns, false).unwrap()).unwrap();
    report.same("etc.resolv_conf", &seen_resolv, &directives(&resolv));
}

/// `/etc/hosts` from what only the engine knows: the address it gave the container and what `host-gateway` is.
fn generated_hosts(case: &Value, context: &Context, ours: &Ours) -> Vec<u8> {
    let addresses: Vec<IpAddr> = case["inspect"]["Networks"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|net| [text(&net["IPAddress"]), text(&net["GlobalIPv6Address"])])
        .filter_map(|address| address.parse().ok())
        .collect();
    let gateway: Vec<IpAddr> = strings(&context.engine["host_gateway"])
        .iter()
        .map(|g| g.parse().unwrap())
        .collect();
    hosts_file(HostsInputs {
        hostname: &ours.spec.hostname,
        domainname: &ours.spec.domainname,
        addresses: &addresses,
        extra_hosts: &ours.request.extra_hosts,
        host_gateway: &gateway,
        desktop_names: false,
        ipv6: true,
    })
    .unwrap()
}

fn config(case: &Value, ours: &Ours, report: &mut Report) {
    let config = &case["inspect"]["Config"];
    report.same(
        "config.Hostname",
        text(&config["Hostname"]),
        ours.spec.hostname.as_str(),
    );
    report.same(
        "config.Domainname",
        text(&config["Domainname"]),
        ours.spec.domainname.as_str(),
    );
    report.same(
        "config.User",
        text(&config["User"]),
        ours.spec.user.as_str(),
    );
    report.same(
        "config.Tty",
        &config["Tty"].as_bool().unwrap(),
        &ours.spec.tty,
    );
    report.same(
        "config.OpenStdin",
        &config["OpenStdin"].as_bool().unwrap(),
        &ours.spec.open_stdin,
    );
    let signal = match text(&config["StopSignal"]) {
        "" => 15,
        name => parse_signal(name).unwrap().number(),
    };
    report.same(
        "config.StopSignal",
        &signal,
        &ours.spec.stop_signal.number(),
    );
    let timeout = config["StopTimeout"].as_u64().unwrap_or(10);
    report.same(
        "config.StopTimeout",
        &Some(timeout),
        &ours.spec.stop_timeout.map(|t| t.as_secs()),
    );
    let labels: BTreeMap<String, String> = serde_json::from_value(config["Labels"].clone())
        .ok()
        .unwrap_or_default();
    report.same("config.Labels", &labels, &ours.spec.labels);
    let exposed: BTreeSet<String> = config["ExposedPorts"]
        .as_object()
        .map(|ports| ports.keys().cloned().collect())
        .unwrap_or_default();
    report.same("config.ExposedPorts", &exposed, &ours.spec.exposed_ports);
}

fn ports_and_health(case: &Value, ours: &Ours, report: &mut Report) {
    let inspect = &case["inspect"];
    let mut docker_ports = BTreeSet::new();
    for (key, bindings) in inspect["HostConfig"]["PortBindings"]
        .as_object()
        .into_iter()
        .flatten()
    {
        for binding in bindings.as_array().into_iter().flatten() {
            docker_ports.insert(format!(
                "{key} {} {}",
                text(&binding["HostIp"]),
                text(&binding["HostPort"])
            ));
        }
    }
    let our_ports: BTreeSet<String> = ours
        .request
        .ports
        .iter()
        .map(|port| {
            let host = match port.host_port {
                HostPort::Any => String::new(),
                HostPort::Fixed(one) => one.to_string(),
                HostPort::Range(low, high) => format!("{low}-{high}"),
            };
            let ip = port.host_ip.map(|ip| ip.to_string()).unwrap_or_default();
            format!("{} {ip} {host}", port.container_key())
        })
        .collect();
    report.same("ports.bindings", &docker_ports, &our_ports);

    // Docker stores the merged check with zeroes for defaults; the defaults are applied to both sides alike.
    let stored = &inspect["Config"]["Healthcheck"];
    let nanos = |key: &str| stored[key].as_i64().unwrap_or(0);
    let docker_health = stored.is_object().then(|| HealthOverride {
        test: strings(&stored["Test"]),
        interval: nanos("Interval"),
        timeout: nanos("Timeout"),
        start_period: nanos("StartPeriod"),
        start_interval: nanos("StartInterval"),
        retries: nanos("Retries"),
    });
    let docker_health = resolve_health(None, docker_health.as_ref(), &mut Vec::new()).unwrap();
    report.same("health.config", &docker_health, &ours.spec.health);
}

fn warnings(case: &Value, ours: &Ours, report: &mut Report) {
    let docker: BTreeSet<String> = text(&case["run"]["stderr"])
        .lines()
        .filter_map(|line| line.strip_prefix("WARNING: "))
        .map(str::to_owned)
        .collect();
    let said = ours.cgroup.warnings.iter().chain(&ours.spec.notes);
    let ours: BTreeSet<String> = said
        .filter(|note| !note.starts_with("security option"))
        .cloned()
        .collect();
    report.same("warnings", &docker, &ours);
}
