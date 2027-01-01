//! What Windows keeps of a process from its start: when it was made, in steps of 100 ns. Its environment and its arguments
//! are not read there, and need not be: a dead daemon's Job objects ended every tree it started.
// Win32 calls: each unsafe block below does one thing and carries its SAFETY reason.
#![allow(unsafe_code)]

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// When process `pid` was made; `None` when it has ended, or is another user's that may not be looked at.
pub(super) fn mark(pid: u32) -> Option<String> {
    // One that has ended can be opened for as long as somebody holds it.
    if !crate::process::alive(pid) {
        return None;
    }
    // SAFETY: OpenProcess takes plain values and returns a handle or null; no pointers are passed.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let none = || FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut made, mut ended, mut kernel, mut user) = (none(), none(), none(), none());
    // SAFETY: `handle` is a live process handle and the four are live locals that the call writes.
    let ok = unsafe { GetProcessTimes(handle, &mut made, &mut ended, &mut kernel, &mut user) };
    // SAFETY: `handle` was opened above and is closed exactly once.
    unsafe { CloseHandle(handle) };
    let at = u64::from(made.dwHighDateTime) << 32 | u64::from(made.dwLowDateTime);
    (ok != 0 && at != 0).then(|| at.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::mark;
    use crate::identity::{Presence, presence};

    #[test]
    fn a_process_has_one_mark_while_it_lives_and_none_after() {
        let me = mark(std::process::id()).unwrap();
        assert_eq!(mark(std::process::id()).as_deref(), Some(me.as_str()));
        // It waits for its input, which it has for as long as this holds the other end.
        let mut child = std::process::Command::new("cmd")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let its = mark(child.id()).unwrap();
        assert_ne!(its, me);
        assert_eq!(presence(child.id()), Presence::Here);
        child.kill().unwrap();
        child.wait().unwrap();
        // Its handle is held still.
        assert_eq!(mark(child.id()), None);
        assert_eq!(presence(child.id()), Presence::Gone);
    }
}
