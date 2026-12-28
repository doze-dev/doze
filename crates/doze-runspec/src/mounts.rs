use doze_order::Order;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::error::clean_path;
use crate::request::{ContainerRequest, Mount, Propagation};
use crate::tmpfs;

/// A file the engine writes for the container and mounts over the image's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeneratedFile {
    /// `/etc/resolv.conf`
    ResolvConf,
    /// `/etc/hostname`
    Hostname,
    /// `/etc/hosts`
    Hosts,
    /// The doze root certificate alone ([`crate::trust::ROOT_FILE`]), from [`crate::EtcFiles::ca`].
    DozeCa,
    /// The system bundle with the doze root after the image's own roots ([`crate::trust::BUNDLE_FILE`]): the agent
    /// reads the image's file and adds [`crate::EtcFiles::ca`].
    CaBundle,
}

/// Where a mount's content comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MountSource {
    /// A kernel file system; the text is the device name to pass (`proc`, `tmpfs`, `shm`).
    Kernel(String),
    /// A path on the host.
    HostPath(String),
    /// A volume kept by the engine.
    Volume {
        /// Its name; `None` is a new anonymous volume.
        name: Option<String>,
        /// A directory inside the volume to mount in place of its root.
        subpath: Option<String>,
        /// Whether to copy the image's content at the destination into the volume first, if the volume is empty.
        copy_up_if_empty: bool,
        /// It held data: when it is not there the container must not start, for a new one would be empty.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        must_exist: bool,
    },
    /// A file the engine generates.
    Generated(GeneratedFile),
    /// The engine's init binary, for a container that asked for one.
    InitBinary,
}

/// One mount to make inside the container's root, in the order given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedMount {
    /// The absolute, cleaned path in the container.
    pub destination: String,
    /// The file system type: `proc`, `tmpfs`, `bind` and so on.
    pub fstype: String,
    /// Where the content comes from.
    pub source: MountSource,
    /// Options as `mount(8)` and the OCI runtime spec write them (`ro`, `rbind`, `rprivate`, `size=64m`).
    pub options: Vec<String>,
}

/// The user's mounts, checked and in mounting order, with what they need of the root mount.
#[derive(Debug)]
pub(crate) struct UserMounts {
    pub(crate) mounts: Vec<PlannedMount>,
    pub(crate) rootfs_propagation: Propagation,
}

/// Checks the request's mounts, its `--tmpfs` map and the image's volumes, and turns them into mounts.
///
/// An image volume becomes an anonymous volume unless a mount of the request is at the same path. The result is
/// sorted by depth, so a parent is mounted before what is under it; ties keep the order of the request.
pub(crate) fn user_mounts(
    request: &ContainerRequest,
    image_volumes: &[String],
) -> Result<UserMounts, Error> {
    let mut taken = BTreeSet::new();
    let mut mounts = Vec::new();
    let mut rootfs_propagation = Propagation::RPrivate;
    for mount in &request.mounts {
        let planned = plan_one(mount)?;
        if !taken.insert(planned.destination.clone()) {
            return Err(duplicate(&planned.destination));
        }
        if let Mount::Bind {
            propagation: Some(p),
            ..
        } = mount
        {
            rootfs_propagation = widen(rootfs_propagation, *p);
        }
        mounts.push(planned);
    }
    for (path, options) in &request.tmpfs {
        let destination = check_target("tmpfs", path)?;
        if !taken.insert(destination.clone()) {
            return Err(duplicate(&destination));
        }
        mounts.push(PlannedMount {
            destination,
            fstype: "tmpfs".to_owned(),
            source: MountSource::Kernel("tmpfs".to_owned()),
            options: tmpfs::map_options(options)?,
        });
    }
    for path in image_volumes {
        let destination = clean_path(path);
        if destination.starts_with('/') && destination != "/" && taken.insert(destination.clone()) {
            mounts.push(volume(destination, None, None, false, false));
        }
    }
    mounts.order_by_key(|m| depth(&m.destination));
    Ok(UserMounts {
        mounts,
        rootfs_propagation,
    })
}

pub(crate) fn depth(path: &str) -> usize {
    path.matches('/').count()
}

fn duplicate(destination: &str) -> Error {
    Error::invalid(format!("Duplicate mount point: {destination}"))
}

/// Moby's rule for the root mount: a shared bind needs a shared root, a slave bind at least a slave one.
fn widen(root: Propagation, wanted: Propagation) -> Propagation {
    use Propagation::{RShared, RSlave, Shared, Slave};
    match (wanted, root) {
        (Shared | RShared, Shared | RShared) => root,
        (Shared | RShared, _) => Shared,
        (Slave | RSlave, Shared | RShared | Slave | RSlave) => root,
        (Slave | RSlave, _) => RSlave,
        _ => root,
    }
}

fn config_error(kind: &str, why: impl std::fmt::Display) -> Error {
    Error::invalid(format!("invalid mount config for type {kind:?}: {why}"))
}

fn must_be_absolute(kind: &str, path: &str) -> Result<(), Error> {
    if path.starts_with('/') {
        Ok(())
    } else {
        Err(config_error(
            kind,
            format!("invalid mount path: '{path}' mount path must be absolute"),
        ))
    }
}

/// The destination, cleaned: not empty, not the root, absolute.
fn check_target(kind: &str, target: &str) -> Result<String, Error> {
    if target.is_empty() {
        return Err(config_error(kind, "field Target must not be empty"));
    }
    let cleaned = clean_path(target);
    if cleaned == "/" {
        return Err(config_error(
            kind,
            "invalid specification: destination can't be '/'",
        ));
    }
    must_be_absolute(kind, target)?;
    Ok(cleaned)
}

fn bind_options(read_only: bool, propagation: Propagation) -> Vec<String> {
    let mut options = vec!["rbind".to_owned()];
    if read_only {
        options.push("ro".to_owned());
    }
    options.push(propagation.as_str().to_owned());
    options
}

fn volume(
    destination: String,
    name: Option<String>,
    subpath: Option<String>,
    read_only: bool,
    nocopy: bool,
) -> PlannedMount {
    PlannedMount {
        destination,
        fstype: "bind".to_owned(),
        // Copy-up fills the volume's root; with a subpath there is no one image path that stands for it.
        source: MountSource::Volume {
            must_exist: false,
            copy_up_if_empty: !nocopy && subpath.is_none(),
            name,
            subpath,
        },
        // Moby names no propagation for a volume, and under runc the mount ends up a slave of the engine's own
        // mount of the volume: said outright here, since this plan is all the agent has.
        options: bind_options(read_only, Propagation::RSlave),
    }
}

fn plan_one(mount: &Mount) -> Result<PlannedMount, Error> {
    let kind = mount.kind();
    let destination = check_target(kind, mount.target())?;
    match mount {
        Mount::Bind {
            source,
            read_only,
            propagation,
            ..
        } => {
            if source.is_empty() {
                return Err(config_error(kind, "field Source must not be empty"));
            }
            must_be_absolute(kind, source)?;
            Ok(PlannedMount {
                destination,
                fstype: "bind".to_owned(),
                source: MountSource::HostPath(clean_path(source)),
                options: bind_options(*read_only, propagation.unwrap_or(Propagation::RPrivate)),
            })
        }
        Mount::Volume {
            name,
            read_only,
            nocopy,
            subpath,
            ..
        } => {
            let name = name.clone().filter(|n| !n.is_empty());
            let subpath = subpath.clone().filter(|s| !s.is_empty());
            check_volume(name.as_deref(), subpath.as_deref())?;
            Ok(volume(destination, name, subpath, *read_only, *nocopy))
        }
        Mount::Tmpfs {
            size_bytes,
            mode,
            read_only,
            ..
        } => Ok(PlannedMount {
            destination,
            fstype: "tmpfs".to_owned(),
            source: MountSource::Kernel("tmpfs".to_owned()),
            options: tmpfs::mount_options(*size_bytes, *mode, *read_only)?,
        }),
    }
}

fn check_volume(name: Option<&str>, subpath: Option<&str>) -> Result<(), Error> {
    match (name, subpath) {
        (None, Some(_)) => {
            return Err(config_error(
                "volume",
                "must not set Subpath when using anonymous volumes",
            ));
        }
        (_, Some(sub)) if !is_local(sub) => {
            return Err(config_error(
                "volume",
                "subpath must be a relative path within the volume",
            ));
        }
        _ => {}
    }
    let word = |b: u8| b.is_ascii_alphanumeric();
    let rest = |b: u8| word(b) || matches!(b, b'_' | b'.' | b'-');
    match name.map(str::as_bytes) {
        Some([first, others @ ..]) if !(word(*first) && others.iter().all(|b| rest(*b))) => {
            Err(Error::invalid(format!(
                "{:?} includes invalid characters for a local volume name, only \"[a-zA-Z0-9][a-zA-Z0-9_.-]\" are allowed. If you intended to pass a host directory, use absolute path",
                name.unwrap_or_default()
            )))
        }
        _ => Ok(()),
    }
}

/// Go's `filepath.IsLocal`: a relative path that stays inside where it starts.
fn is_local(path: &str) -> bool {
    let cleaned = clean_path(path);
    !path.is_empty() && !path.starts_with('/') && cleaned != ".." && !cleaned.starts_with("../")
}
