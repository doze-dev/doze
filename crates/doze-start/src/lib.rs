//! Starting a program so that it has none of this process's open files but its standard ones.
//!
//! A file that a program has by accident stays open for as long as it runs, whatever this process does: a port goes on
//! listening and answers nobody, a connection or a pipe has no end for whoever waits for one, a lock stays held. The
//! standard library asks for each file it opens that no program is to have it. macOS takes that for a socket or a pipe only
//! in a second step, and a program that another thread starts between the two has the file (12 of 4,545 listeners opened
//! beside 200 starts). A file that this process was itself started with (a test runner's descriptor 3) is marked by nobody.
//!
//! So the program that is started marks them all, in the moment between fork and exec, when no other thread can open one.
//! That costs about 0.9 ms for each start on macOS, whatever memory this process has, and 0.15 us for each open file.
//!
//! Every program doze starts is made by [`program`]; `cargo xtask lint-start` refuses another way in the sources. One that is
//! to have the person's own files (`doze run diff <(a) <(b)`) says so there.

use std::ffi::OsStr;
use std::process::Command;

/// `Command::new`, for a program that gets no open file of this process but its input, its output and its errors. What is
/// handed over goes there: one with a number of its own would not arrive.
///
/// Windows hands down only what is asked for.
#[must_use]
pub fn program(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)] // Windows has no hook to add
    let mut cmd = Command::new(program); // start:as-is, this is the way
    #[cfg(unix)]
    unix::keep_files(&mut cmd);
    cmd
}

#[cfg(unix)]
mod unix {
    use std::os::unix::process::CommandExt as _;
    use std::process::Command;

    /// The first descriptor that is not a standard one.
    const FIRST: libc::c_int = 3;

    #[allow(unsafe_code)] // the one pre_exec hook; its SAFETY reason is below
    pub(super) fn keep_files(cmd: &mut Command) {
        let hook = || {
            mark();
            Ok(())
        };
        // SAFETY: the hook runs in the child between fork and exec. It makes system calls alone, allocates nothing and
        // takes no lock, so it is async-signal-safe.
        unsafe { cmd.pre_exec(hook) };
    }

    /// Each open file of this process is closed when it becomes another program. The standard library's own pipe, which
    /// tells that the exec failed, is marked so already. One that cannot be marked is left as it is: the start goes on.
    #[cfg(target_os = "macos")]
    #[allow(unsafe_code)] // three system calls, each with its reason
    fn mark() {
        /// `PROC_PIDLISTFDS` of `sys/proc_info.h`, and the size of what it lists for each file.
        const LIST_FILES: libc::c_int = 1;
        const EACH: libc::c_int = 8;
        // SAFETY: getpid has no preconditions.
        let me = unsafe { libc::getpid() };
        // SAFETY: with no buffer the system only says how much one would hold: a place for each descriptor up to the
        // highest open one and a few over. Asked here and not before the fork, so none was opened since.
        let size = unsafe { libc::proc_pidinfo(me, LIST_FILES, 0, std::ptr::null_mut(), 0) };
        for fd in FIRST..size / EACH {
            // SAFETY: fcntl reads its integers alone; a number that is no open file is an error, which changes nothing.
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    }

    /// In one call; a kernel before 5.11 does not know it. There a program may have what this process was started with; what
    /// this process opens is marked in the same step as it is opened.
    #[cfg(target_os = "linux")]
    #[allow(unsafe_code)] // one system call
    fn mark() {
        const MARK: libc::c_uint = 4; // CLOSE_RANGE_CLOEXEC
        // SAFETY: close_range reads its three integers alone, and with this flag closes nothing.
        unsafe { libc::syscall(libc::SYS_close_range, FIRST, libc::c_uint::MAX, MARK) };
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn mark() {}
}
