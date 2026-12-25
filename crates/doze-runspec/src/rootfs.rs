use doze_order::Order;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::error::clean_path;
use crate::mounts::{GeneratedFile, MountSource, PlannedMount, depth, user_mounts};
use crate::request::{ContainerRequest, Device, Propagation};
use crate::resolve::INIT_PATH;
use crate::security::parse_security_opts;

/// A device node to create under the container's `/dev`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceNode {
    /// Where it goes.
    pub path: String,
    /// The major number (all the standard ones are character devices).
    pub major: u32,
    /// The minor number.
    pub minor: u32,
    /// The permission bits.
    pub mode: u32,
}

/// Everything about the container's file system view that the agent sets up, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountPlan {
    /// Whether the root file system is remounted read-only once everything is in place.
    pub rootfs_read_only: bool,
    /// The propagation of the root mount.
    pub rootfs_propagation: Propagation,
    /// The mounts, in the order to make them.
    pub mounts: Vec<PlannedMount>,
    /// The device nodes to create in `/dev`.
    pub devices: Vec<DeviceNode>,
    /// Host devices the request passes in; the agent reads their numbers from the host path.
    pub host_devices: Vec<Device>,
    /// Whether every host device is made available (privileged).
    pub all_host_devices: bool,
    /// Symlinks to create in `/dev`: link path and what it points at.
    pub dev_symlinks: Vec<(String, String)>,
    /// Whether `/dev/console` is bound to the container's terminal.
    pub console: bool,
    /// Paths to hide: a file gets `/dev/null` over it, a directory an empty read-only tmpfs.
    pub masked_paths: Vec<String>,
    /// Paths to remount read-only.
    pub read_only_paths: Vec<String>,
}

/// Moby's default masked paths. Moby also masks `/sys/devices/system/cpu/cpu<N>/thermal_throttle` for each CPU
/// that has one; that needs a look at the machine, so it is the agent's to add.
pub const MASKED_PATHS: [&str; 12] = [
    "/proc/acpi",
    "/proc/asound",
    "/proc/interrupts",
    "/proc/kcore",
    "/proc/keys",
    "/proc/latency_stats",
    "/proc/sched_debug",
    "/proc/scsi",
    "/proc/timer_list",
    "/proc/timer_stats",
    "/sys/devices/virtual/powercap",
    "/sys/firmware",
];

/// Moby's default read-only paths.
pub const READ_ONLY_PATHS: [&str; 5] = [
    "/proc/bus",
    "/proc/fs",
    "/proc/irq",
    "/proc/sys",
    "/proc/sysrq-trigger",
];

const DEVICES: [(&str, u32, u32); 6] = [
    ("/dev/null", 1, 3),
    ("/dev/zero", 1, 5),
    ("/dev/full", 1, 7),
    ("/dev/random", 1, 8),
    ("/dev/urandom", 1, 9),
    ("/dev/tty", 5, 0),
];

const DEV_SYMLINKS: [(&str, &str); 6] = [
    ("/dev/fd", "/proc/self/fd"),
    ("/dev/stdin", "/proc/self/fd/0"),
    ("/dev/stdout", "/proc/self/fd/1"),
    ("/dev/stderr", "/proc/self/fd/2"),
    ("/dev/ptmx", "pts/ptmx"),
    ("/dev/core", "/proc/kcore"),
];

const DEFAULT_SHM_BYTES: i64 = 64 * 1024 * 1024;

fn kernel(destination: &str, fstype: &str, device: &str, options: &[&str]) -> PlannedMount {
    PlannedMount {
        destination: destination.to_owned(),
        fstype: fstype.to_owned(),
        source: MountSource::Kernel(device.to_owned()),
        options: options.iter().map(|o| (*o).to_owned()).collect(),
    }
}

/// The mounts every container starts with. `/sys` and the cgroup tree are read-only unless privileged.
fn base_mounts(privileged: bool, shm_bytes: i64) -> Vec<PlannedMount> {
    let guarded: &[&str] = if privileged {
        &["nosuid", "noexec", "nodev"]
    } else {
        &["nosuid", "noexec", "nodev", "ro"]
    };
    let mut shm = kernel(
        "/dev/shm",
        "tmpfs",
        "shm",
        &["nosuid", "noexec", "nodev", "mode=1777"],
    );
    shm.options.push(format!("size={shm_bytes}"));
    vec![
        kernel("/proc", "proc", "proc", &["nosuid", "noexec", "nodev"]),
        kernel("/sys", "sysfs", "sysfs", guarded),
        kernel(
            "/dev",
            "tmpfs",
            "tmpfs",
            &["nosuid", "strictatime", "mode=755", "size=65536k"],
        ),
        kernel(
            "/dev/pts",
            "devpts",
            "devpts",
            &[
                "nosuid",
                "noexec",
                "newinstance",
                "ptmxmode=0666",
                "mode=0620",
                "gid=5",
            ],
        ),
        shm,
        kernel(
            "/dev/mqueue",
            "mqueue",
            "mqueue",
            &["nosuid", "noexec", "nodev"],
        ),
        kernel("/sys/fs/cgroup", "cgroup2", "cgroup", guarded),
    ]
}

fn generated(destination: &str, file: GeneratedFile, read_only: bool) -> PlannedMount {
    let mut options = vec!["rbind".to_owned()];
    if read_only {
        options.push("ro".to_owned());
    }
    options.push("rprivate".to_owned());
    PlannedMount {
        destination: destination.to_owned(),
        fstype: "bind".to_owned(),
        source: MountSource::Generated(file),
        options,
    }
}

fn check_devices(devices: &[Device]) -> Result<Vec<Device>, Error> {
    devices
        .iter()
        .map(|device| {
            let container_path = if device.container_path.is_empty() {
                &device.host_path
            } else {
                &device.container_path
            };
            for path in [&device.host_path, container_path] {
                if !path.starts_with('/') {
                    return Err(Error::invalid(format!("{path} is not an absolute path")));
                }
            }
            let mode = if device.permissions.is_empty() {
                "rwm"
            } else {
                &device.permissions
            };
            let once = |c: char| mode.matches(c).count() <= 1;
            if !mode
                .chars()
                .all(|c| matches!(c, 'r' | 'w' | 'm') && once(c))
            {
                return Err(Error::invalid(format!("bad mode specified: {mode}")));
            }
            Ok(Device {
                host_path: clean_path(&device.host_path),
                container_path: clean_path(container_path),
                permissions: mode.to_owned(),
            })
        })
        .collect()
}

/// Plans the container's mounts: the standard ones, then the user's and the generated `/etc` files sorted so that a
/// parent comes before what is under it.
///
/// A user mount at the path of a standard mount replaces it, and a user mount at `/dev` replaces everything
/// standard under `/dev`. A user mount at `/etc/hosts`, `/etc/hostname` or `/etc/resolv.conf` replaces the
/// generated file. `image_volumes` are the paths of the image's `Volumes` (see [`crate::ProcessSpec`]).
///
/// # Errors
/// A mount Docker refuses (relative or empty destination, `/`, a duplicate destination, a bad tmpfs option, a bad
/// volume name or subpath), a bad device, a negative shm size or a bad security option; in Docker's wording.
pub fn mount_plan(
    request: &ContainerRequest,
    image_volumes: &[String],
) -> Result<MountPlan, Error> {
    let security = parse_security_opts(&request.security_opts, request.privileged)?;
    let shm_bytes = request
        .resources
        .shm_size
        .filter(|s| *s != 0)
        .unwrap_or(DEFAULT_SHM_BYTES);
    if shm_bytes < 0 {
        return Err(Error::invalid("SHM size can not be less than 0"));
    }
    let user = user_mounts(request, image_volumes)?;
    let by_user = |path: &str| user.mounts.iter().any(|m| m.destination == path);
    let own_dev = by_user("/dev");
    let mut mounts: Vec<PlannedMount> = base_mounts(request.privileged, shm_bytes)
        .into_iter()
        .filter(|m| !by_user(&m.destination) && !(own_dev && m.destination.starts_with("/dev/")))
        .collect();
    let mut late = user.mounts.clone();
    let files = [
        ("/etc/resolv.conf", GeneratedFile::ResolvConf),
        ("/etc/hostname", GeneratedFile::Hostname),
        ("/etc/hosts", GeneratedFile::Hosts),
    ];
    for (path, file) in files {
        if !by_user(path) {
            late.push(generated(path, file, request.read_only_rootfs));
        }
    }
    if request.init == Some(true) && !by_user(INIT_PATH) {
        late.push(PlannedMount {
            destination: INIT_PATH.to_owned(),
            fstype: "bind".to_owned(),
            source: MountSource::InitBinary,
            options: vec!["bind".to_owned(), "ro".to_owned(), "rslave".to_owned()],
        });
    }
    late.order_by_key(|m| depth(&m.destination));
    mounts.extend(late);
    let open = security.system_paths_unconfined;
    let listed = |paths: &[&str]| -> Vec<String> {
        if open {
            Vec::new()
        } else {
            paths.iter().map(|p| (*p).to_owned()).collect()
        }
    };
    Ok(MountPlan {
        rootfs_read_only: request.read_only_rootfs,
        rootfs_propagation: user.rootfs_propagation,
        mounts,
        devices: DEVICES
            .iter()
            .map(|(path, major, minor)| DeviceNode {
                path: (*path).to_owned(),
                major: *major,
                minor: *minor,
                mode: 0o666,
            })
            .collect(),
        host_devices: check_devices(&request.devices)?,
        all_host_devices: request.privileged,
        dev_symlinks: DEV_SYMLINKS
            .iter()
            .map(|(l, t)| ((*l).to_owned(), (*t).to_owned()))
            .collect(),
        console: request.tty,
        masked_paths: listed(&MASKED_PATHS),
        read_only_paths: listed(&READ_ONLY_PATHS),
    })
}
