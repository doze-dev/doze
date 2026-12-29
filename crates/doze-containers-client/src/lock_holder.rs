//! Who has the engine's lock, on Linux, where the engine is root's: `lsof` finds a process of root's for nobody but root,
//! but the kernel's own list of locks and a process's control group are for everybody to read.

use std::os::linux::fs::MetadataExt as _;
use std::path::Path;

/// The engine's unit, as its packages and its `install.sh` name it.
const UNIT: &str = "doze-containers.service";

/// The process that has `lock` locked.
pub(crate) fn pid(lock: &Path) -> Option<u32> {
    let file = std::fs::metadata(lock).ok()?;
    let (dev, inode) = (file.st_dev(), file.st_ino());
    // How the C library packs a device's two numbers into one.
    let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff);
    let minor = (dev & 0xff) | ((dev >> 12) & !0xff);
    let locks = std::fs::read_to_string("/proc/locks").ok()?;
    super::locked_by(&locks, &format!("{major:02x}:{minor:02x}:{inode}"))
}

/// Whether the process is the installed service's: systemd starts that one again when it is killed.
pub(crate) fn is_the_service(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
        .is_ok_and(|groups| groups.split(['/', '\n']).any(|part| part == UNIT))
}

/// Whether only root may end the process: it is not of the person who asks.
pub(crate) fn is_anothers(pid: u32) -> bool {
    let me = rustix::process::geteuid();
    !me.is_root()
        && std::fs::metadata(format!("/proc/{pid}")).is_ok_and(|p| p.st_uid() != me.as_raw())
}
