//! What a process listens at on macOS, through libproc: its open files (`PROC_PIDLISTFDS`), and of each that is a socket
//! what the kernel says of it (`PROC_PIDFDSOCKETINFO`).
// libproc calls: each unsafe block below does one thing and carries its SAFETY reason.
#![allow(unsafe_code)]

use super::At;
use std::ffi::c_int;

/// `PROX_FDTYPE_SOCKET`, `PROC_PIDFDSOCKETINFO`, `SOCKINFO_TCP` and `TSI_S_LISTEN` of `sys/proc_info.h`, which `libc` has not.
const IS_SOCKET: u32 = 2;
const SOCKET_INFO: c_int = 3;
const TCP: i32 = 2;
const LISTENS: i32 = 1;

/// `struct socket_fdinfo` of the same file: its size, and where in it the fields are that are read here. The kernel keeps it
/// as it is for the programs built against it.
const SIZE: usize = 792;
const KIND: usize = 256;
const PORT: usize = 268;
const FAMILIES: usize = 288;
const ADDRESS: usize = 312;
const STATE: usize = 344;

/// The most open files one process is asked for.
const MOST_FILES: usize = 64 * 1024;

/// Looks for who listens at one port.
#[derive(Debug)]
pub(super) struct Look {
    port: u16,
    files: Vec<libc::proc_fdinfo>,
}

impl Look {
    // WHY: Linux's can fail, and the two have one shape
    #[allow(clippy::unnecessary_wraps)]
    pub(super) fn at_port(port: u16) -> Option<Look> {
        Some(Look {
            port,
            files: Vec::new(),
        })
    }

    /// Whether one program at the port is known to be all there are: not here, without asking each process.
    #[allow(clippy::unused_self)] // WHY: the same shape as Linux's
    pub(super) fn only_one(&self) -> bool {
        false
    }

    /// Where `pid` listens at the port; `None`: nowhere, or it is not ours to look at.
    pub(super) fn at(&mut self, pid: u32) -> Option<At> {
        let pid = c_int::try_from(pid).ok()?;
        let port = self.port;
        let n = self.read_files(pid)?;
        let files = self.files.iter().take(n);
        files
            .filter(|f| f.proc_fdtype == IS_SOCKET)
            .filter_map(|f| at(&socket(pid, f.proc_fd)?, port))
            .max()
    }

    /// Reads the open files of `pid`, and says how many.
    fn read_files(&mut self, pid: c_int) -> Option<usize> {
        let each = std::mem::size_of::<libc::proc_fdinfo>();
        if self.files.is_empty() {
            self.grow(1024);
        }
        loop {
            let bytes = c_int::try_from(self.files.len() * each).ok()?;
            let to = self.files.as_mut_ptr().cast();
            // SAFETY: `files` holds `bytes` writable bytes, and the call writes no more than that.
            let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, to, bytes) };
            let n = usize::try_from(n).ok().filter(|n| *n > 0)? / each;
            if n < self.files.len() || n >= MOST_FILES {
                return Some(n);
            }
            // Full: there may be more.
            self.grow(n * 4);
        }
    }

    fn grow(&mut self, to: usize) {
        let none = libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0,
        };
        self.files.resize(to, none);
    }
}

/// What the kernel says of `pid`'s open file `fd`, a socket.
fn socket(pid: c_int, fd: i32) -> Option<[u8; SIZE]> {
    let mut info = [0u8; SIZE];
    let size = c_int::try_from(SIZE).ok()?;
    let to = info.as_mut_ptr().cast();
    // SAFETY: `info` holds `size` writable bytes, and the call writes no more than that.
    let got = unsafe { libc::proc_pidfdinfo(pid, fd, SOCKET_INFO, to, size) };
    (got == size).then_some(info)
}

/// Where the socket of `info` listens, if it does at `port`.
fn at(info: &[u8; SIZE], port: u16) -> Option<At> {
    let word = |at: usize| Some(i32::from_ne_bytes(*info.get(at..)?.first_chunk()?));
    if word(KIND)? != TCP || word(STATE)? != LISTENS {
        return None;
    }
    if u16::from_be_bytes(*info.get(PORT..)?.first_chunk()?) != port {
        return None;
    }
    let address: &[u8; 16] = info.get(ADDRESS..)?.first_chunk()?;
    // Bit 1: IPv4. An IPv6 socket that takes IPv4 too has both.
    let four = info.get(FAMILIES)? & 1 != 0;
    let [.., a, b, c, d] = *address;
    match ([a, b, c, d], address.iter().all(|b| *b == 0)) {
        _ if !four => Some(At::Six),
        (_, true) | ([0, 0, 0, 0], _) => Some(At::Every),
        ([127, 0, 0, 1], _) => Some(At::Here),
        // Another address of this machine's: a connection to 127.0.0.1 does not reach it.
        _ => None,
    }
}
