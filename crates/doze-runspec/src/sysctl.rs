use serde::{Deserialize, Serialize};

use crate::Error;

/// Which of the container's own namespaces a kernel setting lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SysctlScope {
    /// The IPC namespace: `kernel.shm*`, `kernel.msg*`, `kernel.sem`, `fs.mqueue.*`.
    Ipc,
    /// The network namespace: `net.*`.
    Net,
    /// The UTS namespace: `kernel.domainname`.
    Uts,
}

/// Which namespaces the container shares with its host, which decides what it may set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SysctlHost {
    /// The container uses the host's network namespace.
    pub host_network: bool,
    /// The container uses the host's IPC namespace.
    pub host_ipc: bool,
}

const IPC: &[&str] = &[
    "kernel.msgmax",
    "kernel.msgmnb",
    "kernel.msgmni",
    "kernel.sem",
    "kernel.shmall",
    "kernel.shmmax",
    "kernel.shmmni",
    "kernel.shm_rmid_forced",
];

/// Checks one setting the way runc does and says which namespace it belongs to. `/` is accepted for `.`.
///
/// runc makes no exception for a privileged container, so neither does this.
///
/// # Errors
/// A setting that is not namespaced (`vm.max_map_count`), one whose namespace is the host's, or
/// `kernel.hostname`; each in runc's wording.
pub fn check_sysctl(name: &str, host: SysctlHost) -> Result<SysctlScope, Error> {
    let name = normalise(name);
    if IPC.contains(&name.as_str()) || name.starts_with("fs.mqueue.") {
        return if host.host_ipc {
            Err(Error::invalid(format!(
                "sysctl {name:?} is not allowed in the hosts ipc namespace"
            )))
        } else {
            Ok(SysctlScope::Ipc)
        };
    }
    if name.starts_with("net.") {
        return if host.host_network {
            Err(Error::invalid(format!(
                "sysctl {name:?} not allowed in host network namespace"
            )))
        } else {
            Ok(SysctlScope::Net)
        };
    }
    match name.as_str() {
        "kernel.domainname" => Ok(SysctlScope::Uts),
        "kernel.hostname" => Err(Error::invalid(
            "sysctl \"kernel.hostname\" is not allowed as it conflicts with the OCI \"hostname\" field",
        )),
        _ => Err(Error::invalid(format!(
            "sysctl {name:?} is not in a separate kernel namespace"
        ))),
    }
}

/// The file under `/proc/sys` that holds a setting.
#[must_use]
pub fn sysctl_path(name: &str) -> String {
    let path: String = normalise(name).chars().map(swap).collect();
    format!("/proc/sys/{path}")
}

/// runc's rule: if the first separator is a `.`, the name is already dotted; otherwise `/` and `.` swap, so
/// `net/ipv4/conf/eth0.100/forwarding` keeps the dot of the interface name out of the way.
fn normalise(name: &str) -> String {
    match name.find(['.', '/']) {
        Some(at) if name.as_bytes().get(at) == Some(&b'/') => name.chars().map(swap).collect(),
        _ => name.to_owned(),
    }
}

fn swap(c: char) -> char {
    match c {
        '/' => '.',
        '.' => '/',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: SysctlHost = SysctlHost {
        host_network: false,
        host_ipc: false,
    };

    #[test]
    fn namespaced_settings_pass() {
        for (name, scope) in [
            ("net.ipv4.ip_forward", SysctlScope::Net),
            ("net/core/somaxconn", SysctlScope::Net),
            ("kernel.shmmax", SysctlScope::Ipc),
            ("kernel.shm_rmid_forced", SysctlScope::Ipc),
            ("kernel.msgmnb", SysctlScope::Ipc),
            ("kernel.sem", SysctlScope::Ipc),
            ("fs.mqueue.msg_max", SysctlScope::Ipc),
            ("kernel.domainname", SysctlScope::Uts),
        ] {
            assert_eq!(check_sysctl(name, OWN).unwrap(), scope, "{name}");
        }
    }

    #[test]
    fn the_rest_fail_in_runcs_words() {
        let text = |name: &str, host| check_sysctl(name, host).unwrap_err().to_string();
        assert_eq!(
            text("vm.max_map_count", OWN),
            "sysctl \"vm.max_map_count\" is not in a separate kernel namespace"
        );
        assert_eq!(
            text("kernel.shmfoo", OWN),
            "sysctl \"kernel.shmfoo\" is not in a separate kernel namespace"
        );
        assert!(text("kernel.hostname", OWN).contains("conflicts with the OCI"));
        let host = SysctlHost {
            host_network: true,
            host_ipc: true,
        };
        assert_eq!(
            text("net.ipv4.ip_forward", host),
            "sysctl \"net.ipv4.ip_forward\" not allowed in host network namespace"
        );
        assert_eq!(
            text("kernel.sem", host),
            "sysctl \"kernel.sem\" is not allowed in the hosts ipc namespace"
        );
    }

    #[test]
    fn paths_follow_the_separators() {
        assert_eq!(
            sysctl_path("net.core.somaxconn"),
            "/proc/sys/net/core/somaxconn"
        );
        assert_eq!(
            sysctl_path("net/ipv4/conf/eth0.100/forwarding"),
            "/proc/sys/net/ipv4/conf/eth0.100/forwarding"
        );
    }
}
