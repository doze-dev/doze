//! What a launchd job asks of launchd and of its socket (macOS): the listening socket launchd made for it (`Sockets` in
//! the job's plist, handed over by `launch_activate_socket`), and who is at the other end of a connection to it. doze's
//! repair helper (`doze_names::fixd`) is socket-activated: launchd holds the socket, starts the helper on the first
//! connection, and the helper exits when idle.
//!
//! Elsewhere every call says it is not supported.

use std::io;
use std::os::unix::net::UnixStream;

/// The listening sockets launchd made for the job's `Sockets` entry `name`, owned by the caller from here on. Only a
/// process launchd started as that job gets any; anything else gets an error (`ESRCH` when not run by launchd,
/// `ENOENT` when the job has no such entry).
pub fn activate_socket(name: &str) -> io::Result<Vec<std::os::fd::OwnedFd>> {
    imp::activate_socket(name)
}

/// The user id of the process at the other end of a connected unix socket, as the kernel says (`getpeereid`): the
/// credentials it had when it connected, which it cannot claim to be someone else's.
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    imp::peer_uid(stream)
}

/// The process id at the other end (`LOCAL_PEERPID`), for a log line: unlike the user id it says nothing a check may
/// rest on (a pid can be reused).
pub fn peer_pid(stream: &UnixStream) -> io::Result<i32> {
    imp::peer_pid(stream)
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // launch_activate_socket, getpeereid and getsockopt: each block says why it is sound
mod imp {
    use std::ffi::CString;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;

    unsafe extern "C" {
        /// liblaunch (in libSystem): `int launch_activate_socket(const char *name, int **fds, size_t *cnt)`. On
        /// success `*fds` is a malloc'd array of `*cnt` descriptors the caller owns and frees.
        fn launch_activate_socket(
            name: *const libc::c_char,
            fds: *mut *mut libc::c_int,
            cnt: *mut libc::size_t,
        ) -> libc::c_int;
    }

    pub(super) fn activate_socket(name: &str) -> io::Result<Vec<OwnedFd>> {
        let name = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mut fds: *mut libc::c_int = std::ptr::null_mut();
        let mut cnt: libc::size_t = 0;
        // SAFETY: `name` is a valid C string for the call; `fds` and `cnt` are valid out-pointers launchd fills.
        let err = unsafe { launch_activate_socket(name.as_ptr(), &raw mut fds, &raw mut cnt) };
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err));
        }
        if fds.is_null() {
            return Ok(Vec::new());
        }
        // SAFETY: launchd returned a malloc'd array of `cnt` ints at `fds`, live until it is freed below.
        let all: &[libc::c_int] = unsafe { std::slice::from_raw_parts(fds, cnt) };
        let mut out = Vec::with_capacity(cnt);
        for &fd in all {
            // SAFETY: each descriptor in the array is open and handed to this process to own; nothing else closes it.
            out.push(unsafe { OwnedFd::from_raw_fd(fd) });
        }
        // SAFETY: `fds` was allocated by launchd with malloc and is freed once, here; the descriptors were copied out.
        unsafe { libc::free(fds.cast()) };
        Ok(out)
    }

    pub(super) fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
        let (mut uid, mut gid): (libc::uid_t, libc::gid_t) = (0, 0);
        // SAFETY: the descriptor is a connected socket for the call's length; `uid` and `gid` are valid out-pointers.
        let r = unsafe { libc::getpeereid(stream.as_raw_fd(), &raw mut uid, &raw mut gid) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(uid)
    }

    pub(super) fn peer_pid(stream: &UnixStream) -> io::Result<i32> {
        let mut pid: libc::pid_t = 0;
        let mut len = libc::socklen_t::try_from(std::mem::size_of::<libc::pid_t>())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: the descriptor is a connected unix socket; `pid` has room for `len` bytes, and `len` is valid.
        let r = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&raw mut pid).cast(),
                &raw mut len,
            )
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::io;
    use std::os::unix::net::UnixStream;

    fn unsupported() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "launchd is macOS's")
    }

    pub(super) fn activate_socket(_: &str) -> io::Result<Vec<std::os::fd::OwnedFd>> {
        Err(unsupported())
    }

    pub(super) fn peer_uid(_: &UnixStream) -> io::Result<u32> {
        Err(unsupported())
    }

    pub(super) fn peer_pid(_: &UnixStream) -> io::Result<i32> {
        Err(unsupported())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_connection_is_told_its_peer() {
        let (a, b) = UnixStream::pair().unwrap();
        let me = rustix::process::getuid().as_raw();
        assert_eq!(peer_uid(&a).unwrap(), me);
        assert_eq!(peer_uid(&b).unwrap(), me);
        assert_eq!(
            peer_pid(&a).unwrap(),
            i32::try_from(std::process::id()).unwrap()
        );
    }

    #[test]
    fn a_process_launchd_did_not_start_is_handed_no_socket() {
        assert!(activate_socket("Listener").is_err());
        assert!(activate_socket("bad\0name").is_err());
    }
}
