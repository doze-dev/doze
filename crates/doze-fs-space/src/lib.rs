//! How big a volume is and how much of it this process may still write, on Windows: `GetDiskFreeSpaceExW`, the one call
//! doze-fs cannot make without `unsafe`. Unix gets the same answer from `statvfs` through rustix, which is safe, so it
//! stays in doze-fs and this crate is empty there.

/// The size of a volume and its room, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    /// Every byte of the volume.
    pub total: u64,
    /// The bytes this process may still write (its quota counted, as Explorer shows it).
    pub free: u64,
}

/// The volume that holds `path`.
///
/// # Errors
/// What Windows refuses: the path is not there, or not readable.
#[cfg(windows)]
pub fn room(path: &std::path::Path) -> std::io::Result<Room> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call; `free` and `total` are valid, writable u64s;
    // the third out-pointer may be null (documented as optional), and nothing is kept after the call returns.
    #[allow(unsafe_code)]
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &raw mut free,
            &raw mut total,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(Room { total, free })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_temp_volume_has_a_size_and_room_within_it() {
        let r = room(&std::env::temp_dir()).unwrap();
        assert!(r.total > 0 && r.free <= r.total, "{r:?}");
    }

    #[test]
    fn a_path_that_is_not_there_is_an_error() {
        assert!(room(std::path::Path::new(r"Q:\not\there\at\all")).is_err());
    }
}
