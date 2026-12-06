//! A running container's file system view and limits against the crate's plans.

use std::collections::{BTreeMap, BTreeSet};

use doze_runspec::{
    MASKED_PATHS, MountSource, PlannedMount, Propagation, READ_ONLY_PATHS, sysctl_path,
};
use serde_json::Value;

use super::{Ours, Report, strings, text};

pub(crate) fn compare(case: &Value, ours: &Ours, report: &mut Report) {
    mounts(case, ours, report);
    hidden_paths(case, ours, report);
    devices(case, ours, report);
    cgroup(case, ours, report);
    limits_and_sysctls(case, ours, report);
    copy_up(case, ours, report);
}

fn hidden(path: &str) -> bool {
    MASKED_PATHS.contains(&path)
        || READ_ONLY_PATHS.contains(&path)
        || path.contains("thermal_throttle")
}

fn has(list: &[String], option: &str) -> bool {
    list.iter().any(|o| o == option)
}

fn setting<'a>(list: &'a [String], key: &str) -> Option<&'a str> {
    list.iter()
        .find_map(|o| o.strip_prefix(key)?.strip_prefix('='))
}

/// A tmpfs size as the kernel prints it back: whole kilobytes.
fn kilobytes(size: &str) -> String {
    let (digits, scale) = match size.as_bytes().last() {
        Some(b'k') => (&size[..size.len() - 1], 1),
        Some(b'm') => (&size[..size.len() - 1], 1024),
        Some(b'g') => (&size[..size.len() - 1], 1024 * 1024),
        _ => return format!("{}k", size.parse::<u64>().unwrap() / 1024),
    };
    format!("{}k", digits.parse::<u64>().unwrap() * scale)
}

/// What a planned mount should look like in `/proc/self/mountinfo`.
fn expected(mount: &PlannedMount) -> BTreeMap<&'static str, String> {
    let mut facts = BTreeMap::new();
    let flag = |name: &str| has(&mount.options, name).to_string();
    facts.insert("ro", flag("ro"));
    if let MountSource::Kernel(_) = mount.source {
        // A bind keeps the nosuid, nodev and noexec of where it comes from, so only kernel mounts are held to them.
        facts.insert("fstype", mount.fstype.clone());
        for name in ["nosuid", "nodev", "noexec"] {
            facts.insert(name, flag(name));
        }
        for (key, name) in [
            ("size", "size"),
            ("mode", "mode"),
            ("uid", "uid"),
            ("gid", "gid"),
        ] {
            if let Some(value) = setting(&mount.options, key) {
                let shown = match key {
                    "size" => kilobytes(value),
                    "mode" => value.trim_start_matches('0').to_owned(),
                    _ => value.to_owned(),
                };
                facts.insert(name, shown);
            }
        }
    }
    let propagation = if ["shared", "rshared"].iter().any(|p| has(&mount.options, p)) {
        "shared"
    } else if ["slave", "rslave"].iter().any(|p| has(&mount.options, p)) {
        "slave"
    } else {
        "private"
    };
    facts.insert("propagation", propagation.to_owned());
    facts
}

/// The same facts read from a recorded mountinfo line, limited to the ones the plan speaks about.
fn observed(
    mount: &Value,
    wanted: &BTreeMap<&'static str, String>,
) -> BTreeMap<&'static str, String> {
    let (options, supers) = (strings(&mount["options"]), strings(&mount["super_options"]));
    let fields = strings(&mount["propagation"]);
    let propagation = if fields.iter().any(|f| f.starts_with("shared:")) {
        "shared"
    } else if fields.iter().any(|f| f.starts_with("master:")) {
        "slave"
    } else {
        "private"
    };
    let mut facts = BTreeMap::new();
    for key in wanted.keys() {
        let value = match *key {
            "fstype" => text(&mount["fstype"]).to_owned(),
            "propagation" => propagation.to_owned(),
            "size" | "uid" | "gid" => setting(&supers, key).unwrap_or("").to_owned(),
            // The kernel leaves a tmpfs mode of 1777 unsaid.
            "mode" => setting(&supers, key).unwrap_or("1777").to_owned(),
            flag => has(&options, flag).to_string(),
        };
        facts.insert(*key, value);
    }
    facts
}

fn mounts(case: &Value, ours: &Ours, report: &mut Report) {
    let recorded = case["probe"]["mountinfo"].as_array().unwrap();
    let docker: BTreeMap<&str, &Value> = recorded
        .iter()
        .map(|m| (text(&m["mount_point"]), m))
        .filter(|(path, _)| *path != "/" && !hidden(path))
        // The terminal bound over /dev/console is the plan's `console` flag, compared with the devices.
        .filter(|(path, _)| *path != "/dev/console")
        .collect();
    let planned: BTreeMap<&str, &PlannedMount> = ours
        .plan
        .mounts
        .iter()
        .map(|m| (m.destination.as_str(), m))
        .collect();
    let keys = |map: Vec<&str>| map.into_iter().map(str::to_owned).collect::<BTreeSet<_>>();
    report.same(
        "mounts.destinations",
        &keys(docker.keys().copied().collect()),
        &keys(planned.keys().copied().collect()),
    );
    for (path, mount) in &planned {
        if let Some(seen) = docker.get(path) {
            let wanted = expected(mount);
            report.same(
                &format!("mounts[{path}]"),
                &observed(seen, &wanted),
                &wanted,
            );
        }
    }
    // Docker mounts in the order of the file; a parent must come before its children in ours as in Docker's.
    let order = |paths: Vec<&str>| {
        let user: Vec<String> = paths
            .into_iter()
            .filter(|p| planned_by_user(ours, p))
            .map(str::to_owned)
            .collect();
        user
    };
    let docker_order = order(recorded.iter().map(|m| text(&m["mount_point"])).collect());
    let our_order = order(
        ours.plan
            .mounts
            .iter()
            .map(|m| m.destination.as_str())
            .collect(),
    );
    report.same("mounts.order_of_user_mounts", &docker_order, &our_order);
    let root = recorded
        .iter()
        .find(|m| text(&m["mount_point"]) == "/")
        .unwrap();
    report.same(
        "mounts.root.ro",
        &has(&strings(&root["options"]), "ro"),
        &ours.plan.rootfs_read_only,
    );
    let shared = strings(&root["propagation"])
        .iter()
        .any(|f| f.starts_with("shared:"));
    let wanted = matches!(
        ours.plan.rootfs_propagation,
        Propagation::Shared | Propagation::RShared
    );
    report.same("mounts.root.shared", &shared, &wanted);
}

fn planned_by_user(ours: &Ours, path: &str) -> bool {
    ours.plan.mounts.iter().any(|m| {
        m.destination == path
            && matches!(
                m.source,
                MountSource::HostPath(_) | MountSource::Volume { .. }
            )
    }) || ours
        .request
        .tmpfs
        .keys()
        .any(|t| t.trim_end_matches('/') == path)
}

fn hidden_paths(case: &Value, ours: &Ours, report: &mut Report) {
    let probe = &case["probe"];
    let exists: BTreeSet<String> = strings(&probe["paths_that_exist"]).into_iter().collect();
    let mounted: BTreeSet<String> = probe["mountinfo"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| text(&m["mount_point"]).to_owned())
        .collect();
    let over = |list: &[&str]| -> BTreeSet<String> {
        list.iter()
            .filter(|p| mounted.contains(**p))
            .map(|p| (*p).to_owned())
            .collect()
    };
    // A path that is not there on this kernel cannot be masked; the plan lists it all the same.
    let here = |list: &[String]| -> BTreeSet<String> {
        list.iter()
            .filter(|p| exists.contains(*p))
            .cloned()
            .collect()
    };
    report.same(
        "masked_paths",
        &over(&MASKED_PATHS),
        &here(&ours.plan.masked_paths),
    );
    report.same(
        "read_only_paths",
        &over(&READ_ONLY_PATHS),
        &here(&ours.plan.read_only_paths),
    );
}

fn devices(case: &Value, ours: &Ours, report: &mut Report) {
    let recorded = case["probe"]["dev"].as_array().unwrap();
    let kind = |d: &Value, word: &str| text(&d["kind"]).starts_with(word);
    let mut nodes: BTreeSet<String> = recorded
        .iter()
        .filter(|d| kind(d, "character") || kind(d, "block"))
        .map(|d| {
            format!(
                "{} {}:{} {}",
                text(&d["path"]),
                d["major"],
                d["minor"],
                text(&d["mode"])
            )
        })
        .collect();
    let mut links: BTreeSet<String> = recorded
        .iter()
        .filter(|d| kind(d, "symbolic"))
        .map(|d| format!("{} -> {}", text(&d["path"]), text(&d["target"])))
        .collect();
    let mut planned: BTreeSet<String> = ours
        .plan
        .devices
        .iter()
        .map(|d| format!("{} {}:{} {:o}", d.path, d.major, d.minor, d.mode))
        .collect();
    let planned_links: BTreeSet<String> = ours
        .plan
        .dev_symlinks
        .iter()
        .map(|(link, target)| format!("{link} -> {target}"))
        .collect();
    let console = nodes
        .iter()
        .find(|n| n.starts_with("/dev/console "))
        .cloned();
    report.same("devices.console", &console.is_some(), &ours.plan.console);
    nodes.retain(|n| !n.starts_with("/dev/console "));
    for device in &ours.plan.host_devices {
        let seen = nodes
            .iter()
            .find(|n| n.starts_with(&format!("{} ", device.container_path)))
            .cloned();
        report.same(
            &format!("devices.host[{}]", device.container_path),
            &seen.is_some(),
            &true,
        );
        nodes.retain(|n| Some(n) != seen.as_ref());
    }
    if ours.plan.all_host_devices {
        // A privileged container sees the host's devices, whatever they are; ours must at least be among them.
        nodes.retain(|n| planned.contains(n));
        links.retain(|l| planned_links.contains(l));
        planned.retain(|n| !n.starts_with("/dev/tty "));
        nodes.retain(|n| !n.starts_with("/dev/tty "));
    }
    report.same("devices.nodes", &nodes, &planned);
    report.same("devices.symlinks", &links, &planned_links);
}

fn cgroup(case: &Value, ours: &Ours, report: &mut Report) {
    let defaults = [
        ("memory.max", "max"),
        ("memory.swap.max", "max"),
        ("memory.low", "0"),
        ("cpu.max", "max 100000"),
        ("cpu.weight", "100"),
        ("cpuset.cpus", ""),
        ("pids.max", "max"),
    ];
    for (file, default) in defaults {
        let planned = ours.plan_file(file).unwrap_or(default);
        report.same(
            &format!("cgroup.{file}"),
            text(&case["probe"]["cgroup"][file]),
            planned,
        );
    }
}

impl Ours {
    fn plan_file(&self, name: &str) -> Option<&str> {
        self.cgroup
            .files
            .iter()
            .find(|(file, _)| file == name)
            .map(|(_, content)| content.as_str())
    }
}

const LIMIT_ROWS: [(&str, &str); 15] = [
    ("core", "Max core file size"),
    ("cpu", "Max cpu time"),
    ("data", "Max data size"),
    ("fsize", "Max file size"),
    ("locks", "Max file locks"),
    ("memlock", "Max locked memory"),
    ("msgqueue", "Max msgqueue size"),
    ("nice", "Max nice priority"),
    ("nofile", "Max open files"),
    ("nproc", "Max processes"),
    ("rss", "Max resident set"),
    ("rtprio", "Max realtime priority"),
    ("rttime", "Max realtime timeout"),
    ("sigpending", "Max pending signals"),
    ("stack", "Max stack size"),
];

fn limits_and_sysctls(case: &Value, ours: &Ours, report: &mut Report) {
    let probe = &case["probe"];
    for limit in &ours.request.ulimits {
        let row = LIMIT_ROWS
            .iter()
            .find(|(name, _)| *name == limit.name)
            .unwrap()
            .1;
        let shown = |value: i64| {
            if value == -1 {
                "unlimited".to_owned()
            } else {
                value.to_string()
            }
        };
        let wanted = vec![shown(limit.soft), shown(limit.hard)];
        report.same(
            &format!("ulimit.{}", limit.name),
            &strings(&probe["limits"][row]),
            &wanted,
        );
    }
    for (name, value) in &ours.request.sysctls {
        let dotted = sysctl_path(name)
            .trim_start_matches("/proc/sys/")
            .replace('/', ".");
        let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(seen) = probe["sysctls"][&dotted].as_str() {
            report.same(
                &format!("sysctl.{dotted}"),
                words(seen).as_str(),
                words(value).as_str(),
            );
        }
    }
}

/// A volume was filled from the image exactly when the plan says to copy up.
fn copy_up(case: &Value, ours: &Ours, report: &mut Report) {
    let Some(image) = case["image_listings"].as_object() else {
        return;
    };
    for mount in &ours.plan.mounts {
        let MountSource::Volume {
            copy_up_if_empty, ..
        } = &mount.source
        else {
            continue;
        };
        let Some(in_image) = image.get(&mount.destination) else {
            continue;
        };
        let in_volume = &case["probe"]["listings"][&mount.destination];
        report.same(
            &format!("copy_up[{}]", mount.destination),
            &(in_volume == in_image),
            copy_up_if_empty,
        );
    }
}
