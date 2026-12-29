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

/// Takes the access list from `path`, which is a file of doze's own.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn without_list(path: &std::path::Path) {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt as _;
    // <sys/acl.h>, which libc does not have.
    const ACL_TYPE_EXTENDED: c_int = 0x100;
    unsafe extern "C" {
        fn acl_init(count: c_int) -> *mut c_void;
        fn acl_set_link_np(path: *const c_char, kind: c_int, acl: *mut c_void) -> c_int;
        fn acl_free(acl: *mut c_void) -> c_int;
    }
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: it takes a number and gives a new, empty list, or null.
    let none = unsafe { acl_init(1) };
    if none.is_null() {
        return;
    }
    // SAFETY: the list is the one above; the path is a string that ends in a zero, and both outlive the call.
    unsafe { acl_set_link_np(path.as_ptr(), ACL_TYPE_EXTENDED, none) };
    // SAFETY: the list was made above, is freed once and not used after.
    unsafe { acl_free(none) };
}

/// Only a Mac's list says who may delete a file; elsewhere it is the folder's to say.
#[cfg(not(target_os = "macos"))]
pub(super) fn without_list(_path: &std::path::Path) {}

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
