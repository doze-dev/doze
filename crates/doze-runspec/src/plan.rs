use std::collections::BTreeMap;

use doze_oci::ImageConfig;
use serde::{Deserialize, Serialize};

use crate::caps::{Capability, CapabilitySets, capabilities, capability_sets};
use crate::cgroup::{CgroupPlan, cgroup_plan};
use crate::files::{
    DnsOverrides, HOST_GATEWAY, HostsInputs, hostname_file, hosts_file, parse_extra_host,
    resolv_conf_file,
};
use crate::request::ContainerRequest;
use crate::resolve::{Host, ProcessSpec, resolve};
use crate::rootfs::{MountPlan, mount_plan};
use crate::ulimit::Ulimit;
use crate::user::{ExecUser, resolve_user};
use crate::{Error, Seccomp};

/// What only the machine that will run the container knows, as plain values.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts<'a> {
    /// How many CPUs it has (the guest, on macOS).
    pub cpus: u32,
    /// The contents of its `resolv.conf`; empty when there is none.
    pub resolv_conf: &'a [u8],
    /// The contents of the image's `/etc/passwd` and `/etc/group`, when the caller can read them. An engine whose
    /// images are opaque layer disks cannot, and passes `None`: the agent then resolves the user inside the
    /// container, with the same [`resolve_user`].
    pub passwd_group: Option<(&'a [u8], &'a [u8])>,
}

/// The generated files, as text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EtcFiles {
    /// `/etc/hosts`
    pub hosts: String,
    /// `/etc/hostname`
    pub hostname: String,
    /// `/etc/resolv.conf`
    pub resolv_conf: String,
    /// The doze root certificate (PEM) the container trusts ([`RunPlan::trusting`]); empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ca: String,
}

/// Whether a device rule is for character or block devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    /// A character device.
    Char,
    /// A block device.
    Block,
}

/// One line of the container's device allow list, as runc's `devices` cgroup rules are. Anything no rule allows
/// is denied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRule {
    /// Character or block.
    pub kind: DeviceKind,
    /// The major number; `None` is any.
    pub major: Option<u32>,
    /// The minor number; `None` is any.
    pub minor: Option<u32>,
    /// Whether it may be opened for reading.
    pub read: bool,
    /// Whether it may be opened for writing.
    pub write: bool,
    /// Whether a node for it may be made.
    pub mknod: bool,
}

impl DeviceRule {
    const fn node(major: u32, minor: Option<u32>) -> Self {
        Self {
            kind: DeviceKind::Char,
            major: Some(major),
            minor,
            read: true,
            write: true,
            mknod: true,
        }
    }

    const fn mknod_only(kind: DeviceKind) -> Self {
        Self {
            kind,
            major: None,
            minor: None,
            read: false,
            write: false,
            mknod: true,
        }
    }
}

/// The device rules of a container, as runc and Moby set them up: any node may be made (a node is a name, not
/// access), and only these may be opened: the standard nodes of the plan, `/dev/console` (5:1), `/dev/ptmx` (5:2)
/// and the pseudo-terminals (major 136). A privileged container has no rules at all, which means no filter.
#[must_use]
pub fn device_rules(mounts: &MountPlan) -> Vec<DeviceRule> {
    if mounts.all_host_devices {
        return Vec::new();
    }
    let mut rules = vec![
        DeviceRule::mknod_only(DeviceKind::Char),
        DeviceRule::mknod_only(DeviceKind::Block),
    ];
    rules.extend(
        mounts
            .devices
            .iter()
            .map(|node| DeviceRule::node(node.major, Some(node.minor))),
    );
    rules.extend([
        DeviceRule::node(5, Some(1)),
        DeviceRule::node(5, Some(2)),
        DeviceRule::node(136, None),
    ]);
    rules
}

/// Everything the agent carries out to start one process: the one value the engine hands it.
///
/// Every decision in it was made here, on the host, by this crate's functions. One thing cannot be decided on a
/// host that sees images only as opaque layer disks: **who the user is in numbers**, because that is in the
/// image's `/etc/passwd`. So the plan carries the capability LIST ([`RunPlan::capabilities`]) and the user as
/// text (`process.user`), and the agent calls [`resolve_user`] and then [`capability_sets`] with the uid it
/// found: root gets the list as bounding, effective and permitted; any other user gets it as bounding only. When
/// the host does have the files ([`Facts::passwd_group`]), [`RunPlan::user`] is already resolved and the agent
/// uses it as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunPlan {
    /// What to run: argv, environment, working directory, user as text, names, terminal, init, security options.
    pub process: ProcessSpec,
    /// The user in numbers, when the host could read the image's passwd and group files; otherwise `None`, and
    /// the agent resolves `process.user` inside the container.
    #[serde(default)]
    pub user: Option<ExecUser>,
    /// Extra groups by name or number, for [`resolve_user`] when the agent does the resolving.
    #[serde(default)]
    pub group_add: Vec<String>,
    /// The container's capabilities. See the type's documentation for how they become the five sets.
    pub capabilities: Vec<Capability>,
    /// The mounts in order, the device nodes and links to make in `/dev`, the masked and read-only paths.
    pub mounts: MountPlan,
    /// The devices the container may open and make; empty means no filter (privileged).
    #[serde(default)]
    pub devices: Vec<DeviceRule>,
    /// The cgroup v2 files and their contents.
    pub cgroup: CgroupPlan,
    /// Resource limits of the process.
    #[serde(default)]
    pub ulimits: Vec<Ulimit>,
    /// Kernel settings of the container's namespaces, each already checked by [`crate::check_sysctl`].
    #[serde(default)]
    pub sysctls: BTreeMap<String, String>,
    /// The generated `/etc` files.
    #[serde(default)]
    pub files: EtcFiles,
    /// The container's networking: interfaces, routes, sysctls, the DNS view and the published ports. `None`
    /// until the engine has connected the container to its networks and called [`RunPlan::with_net`].
    #[serde(default)]
    pub net: Option<crate::net::NetPlan>,
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

impl RunPlan {
    /// Plans a container (or an exec into one) from its image's configuration and what was asked: the one call
    /// that yields everything the agent executes.
    ///
    /// # Errors
    /// Whatever [`resolve`], [`mount_plan`], [`cgroup_plan`], [`capabilities`], [`hosts_file`],
    /// [`resolv_conf_file`] or (when the passwd and group files are given) [`resolve_user`] refuse, in Docker's
    /// wording.
    pub fn new(
        image: &ImageConfig,
        request: &ContainerRequest,
        host: &Host,
        facts: Facts<'_>,
    ) -> Result<Self, Error> {
        let process = resolve(image, request, host)?;
        // A draft: [`RunPlan::with_net`] writes the real one when the container starts. What `host-gateway` stands
        // for is known only then, so a line that asks for it is left out here, not refused.
        let mut known = Vec::new();
        for extra in &request.extra_hosts {
            if parse_extra_host(extra)?.1 != HOST_GATEWAY {
                known.push(extra.clone());
            }
        }
        let hosts = hosts_file(HostsInputs {
            hostname: &process.hostname,
            domainname: &process.domainname,
            addresses: &[],
            extra_hosts: &known,
            host_gateway: &[],
            desktop_names: false,
            ipv6: false,
        })?;
        let dns = DnsOverrides {
            servers: &request.dns,
            search: &request.dns_search,
            options: &request.dns_options,
        };
        let user = match facts.passwd_group {
            Some((passwd, group)) => Some(resolve_user(
                &process.user,
                passwd,
                group,
                &request.group_add,
            )?),
            None => None,
        };
        let mounts = mount_plan(request, &process.image_volumes)?;
        Ok(Self {
            user,
            group_add: request.group_add.clone(),
            capabilities: capabilities(request.privileged, &request.cap_add, &request.cap_drop)?,
            devices: device_rules(&mounts),
            mounts,
            cgroup: cgroup_plan(&request.resources, facts.cpus)?,
            ulimits: request.ulimits.clone(),
            sysctls: request.sysctls.clone(),
            files: EtcFiles {
                hosts: text(hosts),
                hostname: text(hostname_file(&process.hostname)),
                resolv_conf: text(resolv_conf_file(facts.resolv_conf, dns, false)?),
                ca: String::new(),
            },
            net: None,
            process,
        })
    }

    /// Adds the network plan made by [`crate::net::net_plan`]. Where that plan writes `/etc/hosts` and
    /// `/etc/resolv.conf` (it knows the container's addresses and whether it has the embedded DNS server), its
    /// files replace the ones made without that knowledge.
    #[must_use]
    pub fn with_net(mut self, net: crate::net::NetPlan) -> Self {
        if let Some(hosts) = &net.hosts {
            self.files.hosts.clone_from(hosts);
        }
        if let Some(resolv_conf) = &net.resolv_conf {
            self.files.resolv_conf.clone_from(resolv_conf);
        }
        self.net = Some(net);
        self
    }

    /// The five capability sets of the process once its user id is known.
    #[must_use]
    pub fn capability_sets(&self, uid: u32) -> CapabilitySets {
        capability_sets(&self.capabilities, uid)
    }

    /// Whether the default system-call filter applies (it does not to a privileged container or one that asked
    /// for `seccomp=unconfined`).
    #[must_use]
    pub fn seccomp_confined(&self) -> bool {
        self.process.security.seccomp == Seccomp::Default
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Resources;

    fn image() -> ImageConfig {
        let json = br#"{"architecture":"arm64","os":"linux","config":{"Cmd":["/bin/sh"],"User":"app","Env":["PATH=/bin"]}}"#;
        ImageConfig::parse(json).unwrap()
    }

    fn host() -> Host {
        Host {
            container_id: "0123456789abcdef".into(),
            ..Host::default()
        }
    }

    /// `docker run --add-host host.docker.internal:host-gateway`: the address is known when it starts, not before.
    #[test]
    fn a_container_may_ask_for_the_host_before_its_address_is_known() {
        let asks = |line: &str| {
            let request = ContainerRequest {
                extra_hosts: vec!["db:10.0.0.9".into(), line.into()],
                ..ContainerRequest::default()
            };
            RunPlan::new(&image(), &request, &host(), Facts::default())
        };
        let hosts = asks("host.docker.internal:host-gateway")
            .unwrap()
            .files
            .hosts;
        assert!(hosts.contains("10.0.0.9\tdb\n"), "{hosts}");
        assert!(!hosts.contains("host.docker.internal"), "{hosts}");
        let refused = asks("box:nowhere").unwrap_err().to_string();
        assert!(
            refused.contains("invalid IP address in add-host"),
            "{refused}"
        );
    }

    #[test]
    fn one_call_plans_everything() {
        let request = ContainerRequest {
            cap_drop: vec!["NET_RAW".into()],
            resources: Resources {
                memory: 64 << 20,
                ..Resources::default()
            },
            ..ContainerRequest::default()
        };
        let plan = RunPlan::new(
            &image(),
            &request,
            &host(),
            Facts {
                cpus: 2,
                ..Facts::default()
            },
        )
        .unwrap();
        assert_eq!(plan.process.argv, ["/bin/sh"]);
        assert_eq!(plan.process.user, "app");
        assert_eq!(
            plan.user, None,
            "the host had no passwd file: the agent resolves the user"
        );
        assert_eq!(plan.capabilities.len(), 13);
        assert_eq!(plan.mounts.mounts.first().unwrap().destination, "/proc");
        assert!(
            plan.cgroup
                .files
                .contains(&("memory.max".to_owned(), (64 << 20).to_string()))
        );
        assert_eq!(plan.files.hostname, "0123456789ab\n");
        assert!(plan.files.hosts.starts_with("127.0.0.1\tlocalhost\n"));
        assert!(plan.files.resolv_conf.contains("nameserver"));
        assert!(plan.seccomp_confined());
        // Root gets the list three times over; a user gets it as the bounding set alone.
        assert_eq!(plan.capability_sets(0).effective.len(), 13);
        let user = plan.capability_sets(1000);
        assert_eq!(
            (
                user.bounding.len(),
                user.effective.len(),
                user.permitted.len()
            ),
            (13, 0, 0)
        );
    }

    #[test]
    fn with_the_images_passwd_the_user_is_resolved_here() {
        let passwd = b"root:x:0:0:root:/root:/bin/sh\napp:x:1000:1000::/home/app:/bin/sh\n";
        let group = b"app:x:1000:\nextra:x:2000:app\n";
        let facts = Facts {
            cpus: 1,
            passwd_group: Some((passwd, group)),
            ..Facts::default()
        };
        let plan = RunPlan::new(&image(), &ContainerRequest::default(), &host(), facts).unwrap();
        let user = plan.user.unwrap();
        assert_eq!(
            (user.uid, user.gid, user.home.as_str()),
            (1000, 1000, "/home/app")
        );
        let missing = ContainerRequest {
            user: Some("bob".into()),
            ..ContainerRequest::default()
        };
        let error = RunPlan::new(&image(), &missing, &host(), facts).unwrap_err();
        assert_eq!(
            error.to_string(),
            "unable to find user bob: no matching entries in passwd file"
        );
    }

    #[test]
    fn the_device_rules_are_runcs_and_a_privileged_container_has_none() {
        let plan = RunPlan::new(
            &image(),
            &ContainerRequest::default(),
            &host(),
            Facts::default(),
        )
        .unwrap();
        let shown: Vec<String> = plan
            .devices
            .iter()
            .map(|r| {
                let number = |n: Option<u32>| n.map_or("*".to_owned(), |n| n.to_string());
                let kind = if r.kind == DeviceKind::Char { 'c' } else { 'b' };
                let access: String = [(r.read, 'r'), (r.write, 'w'), (r.mknod, 'm')]
                    .iter()
                    .filter(|(on, _)| *on)
                    .map(|(_, c)| *c)
                    .collect();
                format!("{kind} {}:{} {access}", number(r.major), number(r.minor))
            })
            .collect();
        assert_eq!(
            shown,
            [
                "c *:* m",
                "b *:* m",
                "c 1:3 rwm",
                "c 1:5 rwm",
                "c 1:7 rwm",
                "c 1:8 rwm",
                "c 1:9 rwm",
                "c 5:0 rwm",
                "c 5:1 rwm",
                "c 5:2 rwm",
                "c 136:* rwm"
            ]
        );
        let privileged = ContainerRequest {
            privileged: true,
            ..ContainerRequest::default()
        };
        let plan = RunPlan::new(&image(), &privileged, &host(), Facts::default()).unwrap();
        assert!(plan.devices.is_empty());
        assert!(!plan.seccomp_confined());
        assert_eq!(plan.capabilities.len(), 41);
    }

    #[test]
    fn a_plan_survives_json() {
        let plan = RunPlan::new(
            &image(),
            &ContainerRequest::default(),
            &host(),
            Facts::default(),
        )
        .unwrap();
        let json = serde_json::to_string(&plan).unwrap();
        assert_eq!(serde_json::from_str::<RunPlan>(&json).unwrap(), plan);
    }
}
