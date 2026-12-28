//! The mount plan, mount for mount: the standard mounts, the user's, volumes and copy-up, and Docker's errors.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_runspec::{
    ContainerRequest, Device, GeneratedFile, Mount, MountSource, Propagation, mount_plan,
};

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn destinations(request: &ContainerRequest, volumes: &[&str]) -> Vec<String> {
    let plan = mount_plan(request, &strings(volumes)).unwrap();
    plan.mounts.into_iter().map(|m| m.destination).collect()
}

#[test]
fn the_default_mount_plan() {
    let plan = mount_plan(&ContainerRequest::default(), &[]).unwrap();
    let lines: Vec<String> = plan
        .mounts
        .iter()
        .map(|m| format!("{} {} {}", m.destination, m.fstype, m.options.join(",")))
        .collect();
    assert_eq!(
        lines,
        [
            "/proc proc nosuid,noexec,nodev",
            "/sys sysfs nosuid,noexec,nodev,ro",
            "/dev tmpfs nosuid,strictatime,mode=755,size=65536k",
            "/dev/pts devpts nosuid,noexec,newinstance,ptmxmode=0666,mode=0620,gid=5",
            "/dev/shm tmpfs nosuid,noexec,nodev,mode=1777,size=67108864",
            "/dev/mqueue mqueue nosuid,noexec,nodev",
            "/sys/fs/cgroup cgroup2 nosuid,noexec,nodev,ro",
            "/etc/resolv.conf bind rbind,rprivate",
            "/etc/hostname bind rbind,rprivate",
            "/etc/hosts bind rbind,rprivate",
        ]
    );
    assert_eq!(
        plan.mounts[9].source,
        MountSource::Generated(GeneratedFile::Hosts)
    );
    assert_eq!(plan.rootfs_propagation, Propagation::RPrivate);
    assert!(!plan.rootfs_read_only && !plan.console && !plan.all_host_devices);
    let devices: Vec<_> = plan
        .devices
        .iter()
        .map(|d| (d.path.as_str(), d.major, d.minor, d.mode))
        .collect();
    assert_eq!(devices[0], ("/dev/null", 1, 3, 0o666));
    assert_eq!(devices.len(), 6);
    assert!(
        plan.dev_symlinks
            .contains(&("/dev/stdout".to_owned(), "/proc/self/fd/1".to_owned()))
    );
    assert_eq!(plan.masked_paths.len(), 12);
    assert_eq!(
        plan.read_only_paths,
        [
            "/proc/bus",
            "/proc/fs",
            "/proc/irq",
            "/proc/sys",
            "/proc/sysrq-trigger"
        ]
    );
}

#[test]
fn privileged_and_read_only() {
    let request = ContainerRequest {
        privileged: true,
        read_only_rootfs: true,
        tty: true,
        ..ContainerRequest::default()
    };
    let mut request = request;
    request.resources.shm_size = Some(1 << 30);
    let plan = mount_plan(&request, &[]).unwrap();
    let options = |path: &str| {
        plan.mounts
            .iter()
            .find(|m| m.destination == path)
            .unwrap()
            .options
            .join(",")
    };
    assert_eq!(options("/sys"), "nosuid,noexec,nodev");
    assert_eq!(options("/sys/fs/cgroup"), "nosuid,noexec,nodev");
    assert_eq!(
        options("/dev/shm"),
        "nosuid,noexec,nodev,mode=1777,size=1073741824"
    );
    assert_eq!(options("/etc/hosts"), "rbind,ro,rprivate");
    assert!(plan.masked_paths.is_empty() && plan.read_only_paths.is_empty());
    assert!(plan.rootfs_read_only && plan.console && plan.all_host_devices);

    let mut open = ContainerRequest {
        security_opts: strings(&["systempaths=unconfined"]),
        ..ContainerRequest::default()
    };
    assert!(mount_plan(&open, &[]).unwrap().masked_paths.is_empty());
    open.resources.shm_size = Some(-1);
    assert_eq!(
        mount_plan(&open, &[]).unwrap_err().to_string(),
        "SHM size can not be less than 0"
    );
}

fn with_mounts(mounts: Vec<Mount>) -> ContainerRequest {
    ContainerRequest {
        mounts,
        ..ContainerRequest::default()
    }
}

fn bind(source: &str, target: &str) -> Mount {
    Mount::Bind {
        source: source.to_owned(),
        target: target.to_owned(),
        read_only: false,
        propagation: None,
    }
}

fn volume(name: Option<&str>, target: &str) -> Mount {
    Mount::Volume {
        name: name.map(str::to_owned),
        target: target.to_owned(),
        read_only: false,
        nocopy: false,
        subpath: None,
    }
}

#[test]
fn user_mounts_are_sorted_and_replace_standard_ones() {
    let mut request = with_mounts(vec![
        bind("/src/deep", "/app/node_modules/.cache/"),
        bind("/src", "/app"),
        volume(Some("data"), "/var/lib/data"),
        bind("/my/hosts", "/etc/hosts"),
        Mount::Tmpfs {
            target: "/dev/shm".to_owned(),
            size_bytes: 1 << 20,
            mode: 0,
            read_only: false,
        },
    ]);
    request
        .tmpfs
        .insert("/run".to_owned(), "size=64m".to_owned());
    let got = destinations(&request, &["/var/lib/data", "/var/log/app"]);
    // The standard mounts less the replaced /dev/shm, then everything else by depth, ties in the request's order
    // (mounts, the tmpfs map, the image's volumes, the generated files).
    assert_eq!(
        got,
        [
            "/proc",
            "/sys",
            "/dev",
            "/dev/pts",
            "/dev/mqueue",
            "/sys/fs/cgroup",
            "/app",
            "/run",
            "/etc/hosts",
            "/dev/shm",
            "/etc/resolv.conf",
            "/etc/hostname",
            "/app/node_modules/.cache",
            "/var/lib/data",
            "/var/log/app",
        ]
    );
    let plan = mount_plan(&request, &[]).unwrap();
    let hosts = plan
        .mounts
        .iter()
        .find(|m| m.destination == "/etc/hosts")
        .unwrap();
    assert_eq!(hosts.source, MountSource::HostPath("/my/hosts".to_owned()));
    let shm = plan
        .mounts
        .iter()
        .find(|m| m.destination == "/dev/shm")
        .unwrap();
    assert_eq!(
        shm.options,
        ["noexec", "nosuid", "nodev", "rprivate", "size=1m"]
    );
    let run = plan
        .mounts
        .iter()
        .find(|m| m.destination == "/run")
        .unwrap();
    assert_eq!(
        run.options,
        ["noexec", "nosuid", "nodev", "rprivate", "size=64m"]
    );
}

#[test]
fn volumes_carry_the_copy_up_decision() {
    let request = with_mounts(vec![
        volume(Some("data"), "/data"),
        Mount::Volume {
            name: Some("cold".into()),
            target: "/cold".into(),
            read_only: true,
            nocopy: true,
            subpath: None,
        },
        Mount::Volume {
            name: Some("part".into()),
            target: "/part".into(),
            read_only: false,
            nocopy: false,
            subpath: Some("a/b".into()),
        },
        volume(None, "/anon"),
    ]);
    let plan = mount_plan(&request, &strings(&["/from-image", "/data/"])).unwrap();
    let source = |path: &str| {
        plan.mounts
            .iter()
            .find(|m| m.destination == path)
            .unwrap()
            .source
            .clone()
    };
    let vol = |name: Option<&str>, subpath: Option<&str>, copy| MountSource::Volume {
        must_exist: false,
        name: name.map(str::to_owned),
        subpath: subpath.map(str::to_owned),
        copy_up_if_empty: copy,
    };
    assert_eq!(source("/data"), vol(Some("data"), None, true));
    assert_eq!(source("/cold"), vol(Some("cold"), None, false));
    assert_eq!(source("/part"), vol(Some("part"), Some("a/b"), false));
    assert_eq!(source("/anon"), vol(None, None, true));
    assert_eq!(source("/from-image"), vol(None, None, true));
    assert_eq!(
        plan.mounts
            .iter()
            .filter(|m| m.destination == "/data")
            .count(),
        1
    );
    let cold = plan
        .mounts
        .iter()
        .find(|m| m.destination == "/cold")
        .unwrap();
    assert_eq!(cold.options, ["rbind", "ro", "rslave"]);
}

#[test]
fn bind_options_and_root_propagation() {
    let mut request = with_mounts(vec![Mount::Bind {
        source: "/host/../host/x".into(),
        target: "/x".into(),
        read_only: true,
        propagation: Some(Propagation::RSlave),
    }]);
    let plan = mount_plan(&request, &[]).unwrap();
    let x = plan.mounts.iter().find(|m| m.destination == "/x").unwrap();
    assert_eq!(x.options, ["rbind", "ro", "rslave"]);
    assert_eq!(x.source, MountSource::HostPath("/host/x".to_owned()));
    assert_eq!(plan.rootfs_propagation, Propagation::RSlave);
    request.mounts.push(Mount::Bind {
        source: "/y".into(),
        target: "/y".into(),
        read_only: false,
        propagation: Some(Propagation::Shared),
    });
    assert_eq!(
        mount_plan(&request, &[]).unwrap().rootfs_propagation,
        Propagation::Shared
    );
    assert_eq!(Propagation::parse("rshared").unwrap(), Propagation::RShared);
    assert_eq!(
        Propagation::parse("z").unwrap_err().to_string(),
        "invalid propagation mode: z"
    );
}

#[test]
fn mount_errors_are_dockers() {
    let err = |mounts: Vec<Mount>| {
        let request = ContainerRequest {
            mounts,
            ..ContainerRequest::default()
        };
        mount_plan(&request, &[]).unwrap_err().to_string()
    };
    let head = |kind: &str| format!("invalid mount config for type \"{kind}\": ");
    assert_eq!(
        err(vec![bind("/a", "")]),
        head("bind") + "field Target must not be empty"
    );
    assert_eq!(
        err(vec![bind("/a", "/")]),
        head("bind") + "invalid specification: destination can't be '/'"
    );
    assert_eq!(
        err(vec![bind("/a", "/x/..")]),
        head("bind") + "invalid specification: destination can't be '/'"
    );
    assert_eq!(
        err(vec![bind("/a", "rel")]),
        head("bind") + "invalid mount path: 'rel' mount path must be absolute"
    );
    assert_eq!(
        err(vec![bind("", "/x")]),
        head("bind") + "field Source must not be empty"
    );
    assert_eq!(
        err(vec![bind("rel", "/x")]),
        head("bind") + "invalid mount path: 'rel' mount path must be absolute"
    );
    assert_eq!(
        err(vec![bind("/a", "/x"), volume(Some("vol"), "/x/")]),
        "Duplicate mount point: /x"
    );
    assert_eq!(
        err(vec![bind("/a", "/x/y/../z"), bind("/b", "/x/z")]),
        "Duplicate mount point: /x/z"
    );
}

#[test]
fn volume_and_tmpfs_errors_are_dockers() {
    let err = |mounts: Vec<Mount>| {
        mount_plan(&with_mounts(mounts), &[])
            .unwrap_err()
            .to_string()
    };
    let head = |kind: &str| format!("invalid mount config for type \"{kind}\": ");
    let sub = |name: Option<&str>, subpath: &str| Mount::Volume {
        name: name.map(str::to_owned),
        target: "/v".into(),
        read_only: false,
        nocopy: false,
        subpath: Some(subpath.to_owned()),
    };
    assert_eq!(
        err(vec![sub(None, "a")]),
        head("volume") + "must not set Subpath when using anonymous volumes"
    );
    assert_eq!(
        err(vec![sub(Some("vol"), "../a")]),
        head("volume") + "subpath must be a relative path within the volume"
    );
    assert_eq!(
        err(vec![sub(Some("vol"), "/a")]),
        head("volume") + "subpath must be a relative path within the volume"
    );
    // Docker 29 takes a read-only anonymous volume and a one-letter volume name; so does the plan.
    let ro_anon = Mount::Volume {
        name: None,
        target: "/v".into(),
        read_only: true,
        nocopy: false,
        subpath: None,
    };
    assert!(mount_plan(&with_mounts(vec![ro_anon, volume(Some("x"), "/w")]), &[]).is_ok());
    assert!(
        err(vec![volume(Some("a/b"), "/v")])
            .starts_with("\"a/b\" includes invalid characters for a local volume name")
    );

    let mut request = ContainerRequest::default();
    request.tmpfs.insert("/run".into(), "bogus".into());
    assert_eq!(
        mount_plan(&request, &[]).unwrap_err().to_string(),
        "invalid tmpfs option [\"bogus\"]"
    );
    request.tmpfs.insert("/run".into(), String::new());
    request.mounts = vec![bind("/a", "/run")];
    assert_eq!(
        mount_plan(&request, &[]).unwrap_err().to_string(),
        "Duplicate mount point: /run"
    );
}

#[test]
fn a_user_dev_replaces_everything_under_it_and_devices_are_checked() {
    let mut request = with_mounts(vec![bind("/dev", "/dev")]);
    request.devices = vec![Device {
        host_path: "/dev/fuse".into(),
        container_path: String::new(),
        permissions: String::new(),
    }];
    let plan = mount_plan(&request, &[]).unwrap();
    let under_dev: Vec<_> = plan
        .mounts
        .iter()
        .filter(|m| m.destination.starts_with("/dev"))
        .collect();
    assert_eq!(under_dev.len(), 1);
    assert_eq!(
        under_dev[0].source,
        MountSource::HostPath("/dev".to_owned())
    );
    assert_eq!(plan.host_devices[0].container_path, "/dev/fuse");
    assert_eq!(plan.host_devices[0].permissions, "rwm");
    request.devices[0].permissions = "rwx".into();
    assert_eq!(
        mount_plan(&request, &[]).unwrap_err().to_string(),
        "bad mode specified: rwx"
    );
    request.devices[0].permissions = "rr".into();
    assert!(mount_plan(&request, &[]).is_err());
    request.devices[0] = Device {
        host_path: "dev/fuse".into(),
        container_path: String::new(),
        permissions: "r".into(),
    };
    assert_eq!(
        mount_plan(&request, &[]).unwrap_err().to_string(),
        "dev/fuse is not an absolute path"
    );
}

/// Either side may be the older one: what is not said is `false`, and `false` is not said.
#[test]
fn a_volume_that_must_exist_is_said_only_then() {
    let old = r#"{"Volume":{"name":"data","subpath":null,"copy_up_if_empty":true}}"#;
    let mut v: MountSource = serde_json::from_str(old).unwrap();
    assert_eq!(serde_json::to_string(&v).unwrap(), old);
    let MountSource::Volume { must_exist, .. } = &mut v else {
        panic!("{v:?}");
    };
    assert!(!*must_exist);
    *must_exist = true;
    let said = serde_json::to_string(&v).unwrap();
    assert!(said.contains(r#""must_exist":true"#), "{said}");
    assert_eq!(serde_json::from_str::<MountSource>(&said).unwrap(), v);
}
