//! What a file carries beside its text and its permissions: extended attributes (Finder's tags, an editor's notes) and an
//! access list.

use std::fs::File;

/// Gives `new` what `old` carries. Whether it has all of it now; when it has not, only `old` itself can keep it.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn carried_over(old: &File, new: &File) -> bool {
    use std::os::fd::AsRawFd as _;
    let what = libc::COPYFILE_ACL | libc::COPYFILE_XATTR;
    // SAFETY: both descriptors are open for as long as the two borrows, and no state is asked for, which may be null.
    let done =
        unsafe { libc::fcopyfile(old.as_raw_fd(), new.as_raw_fd(), std::ptr::null_mut(), what) };
    done == 0
}

/// See above. Nothing is copied here, so it is whether `old` carries nothing. SELinux's label is not counted: every file has
/// one, and a new file gets that of its folder.
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn carried_over(old: &File, _new: &File) -> bool {
    let mut names = vec![0u8; 64 * 1024];
    match rustix::fs::flistxattr(old, names.as_mut_slice()) {
        Ok(n) => names
            .get(..n)
            .unwrap_or_default()
            .split(|b| *b == 0)
            .all(|name| name.is_empty() || name == b"security.selinux"),
        // A file system that has none.
        Err(e) => e == rustix::io::Errno::NOTSUP,
    }
}

#[cfg(windows)]
pub(super) fn carried_over(_old: &File, _new: &File) -> bool {
    true
}
