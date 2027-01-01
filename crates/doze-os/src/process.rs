//! Processes by pid: whether one is still there (how the shared `.doze` registry decides a name's holder is gone: a
//! crashed process runs no shutdown hook, so liveness is by pid, not by a clean release), killing a tree a previous
//! daemon left behind, and saying how a process ended in the words doze has always used.

use std::io;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

/// Whether a process with this pid exists. On Unix a process owned by someone else counts (the signal-0 probe says
/// `EPERM`: it exists). On Windows a process that has exited does not count even while some handle keeps its pid
/// reserved (Go's `os.FindProcess` said it did).
pub fn alive(pid: u32) -> bool {
    pid != 0 && imp::alive(pid)
}

/// Whether `pid` is a live process this user owns (may signal). A pid file's process that is another user's is not the
/// one that wrote it (PostgreSQL's own lock check reads EPERM so), e.g. after a reboot reused the number.
pub fn alive_own(pid: u32) -> bool {
    pid != 0 && imp::alive_own(pid)
}

/// Runs `cmd` to its end and gives what it wrote, but not for longer than `most`: then it is killed. For the programs that
/// say something of the system (`lsof`, `scutil`), which look at disks and ask services that may not answer. One that waits
/// for a dead disk does not even end when it is killed, and is not waited for here.
///
/// # Errors
/// It cannot be started, or took too long ([`io::ErrorKind::TimedOut`]).
pub fn output_within(cmd: &mut std::process::Command, most: Duration) -> io::Result<String> {
    use std::io::Read as _;
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let until = Instant::now() + most;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    if let Some(mut out) = child.stdout.take() {
        std::thread::Builder::new()
            .name("doze-output".into())
            .spawn(move || {
                let mut all = Vec::new();
                let _ = out.read_to_end(&mut all);
                let _ = tx.send(all);
            })?;
    }
    let came = rx.recv_timeout(most);
    // It may have closed its output and go on.
    while came.is_ok() && matches!(child.try_wait(), Ok(None)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
        let reap = move || drop(child.wait());
        std::thread::Builder::new()
            .name("doze-reap".into())
            .spawn(reap)?;
    }
    let all = came.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?;
    Ok(String::from_utf8_lossy(&all).into_owned())
}

/// Asks a process to stop: SIGTERM on Unix, which it may catch and finish its work for. Windows has no such polite
/// word for a process doze did not start, so there it is refused.
pub fn terminate(pid: u32) -> std::io::Result<()> {
    if pid == 0 {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    imp::terminate(pid)
}

/// Stops a process at once: SIGKILL on Unix, which it cannot catch. Only ever the exact pid asked for; refused on
/// Windows, as [`terminate`] is.
pub fn kill(pid: u32) -> std::io::Result<()> {
    if pid == 0 {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    imp::kill(pid)
}

/// How many files this process may have open at once (Unix's soft `RLIMIT_NOFILE`); `None` with no such limit, as on
/// Windows.
pub fn open_files_limit() -> Option<u64> {
    imp::open_files_limit()
}

/// This process's user id: whose processes `ps -U` lists. 0 on Windows, which has none.
pub fn uid() -> u32 {
    imp::uid()
}

/// When the process with this pid started (to the second), so a recorded pid is killed only if it is still the
/// process that was recorded: Linux reads `/proc`, macOS asks the kernel. `None` when it is gone or this system cannot say
/// (Windows, which needs no sweep: see [`sweep_needed`]).
pub fn started_at(pid: u32) -> Option<std::time::SystemTime> {
    if pid == 0 {
        return None;
    }
    start::started_at(pid)
}

/// How long the process with this pid has run, to [`AGE_WITHIN`]: for what was started a moment ago, where the seconds of
/// [`started_at`] tell nothing. `None` as there.
pub fn age(pid: u32) -> Option<Duration> {
    if pid == 0 {
        return None;
    }
    start::age(pid)
}

/// How far [`age`] may be from the truth: Linux counts a start in ticks of 10 ms.
pub const AGE_WITHIN: Duration = Duration::from_millis(20);

/// Whether anything recorded under this pid is left: the process itself, or (Unix) a member of the process group it
/// led. On Linux a dying daemon's PDEATHSIG reaches only a tree's leader, so its children can outlive it in the group.
pub fn tree_alive(pid: u32) -> bool {
    pid != 0 && (imp::alive(pid) || imp::group_alive(pid))
}

/// Whether this pid leads its own process group, as every tree's leader does ([`crate::tree::Tree`]): how a record
/// that carries no start time (one an older doze wrote) is told from a process that merely took its pid. Never on
/// Windows, which has no process groups of this kind.
pub fn leads_own_group(pid: u32) -> bool {
    pid != 0 && imp::leads_own_group(pid)
}

/// Whether recorded pids must be swept at start: not on Windows, where a dead daemon's Job objects already ended every
/// tree it started, so a recorded pid that is alive belongs to someone else now.
pub fn sweep_needed() -> bool {
    cfg!(not(windows))
}

/// Kills, by its exact pid, a process tree a previous daemon recorded and could not stop (it was killed itself). On
/// Unix the pid led its own process group ([`crate::tree::Tree`]), so the whole group goes; if the group is gone the
/// process alone is tried. On Windows the process is terminated (its Job object died with the old daemon, which
/// already ended the rest of the tree). A pid that is not there is not an error.
pub fn kill_recorded(pid: u32) -> io::Result<()> {
    if pid == 0 {
        return Ok(());
    }
    imp::kill_recorded(pid)
}

/// How a recorded process tree is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// SIGTERM.
    Terminate,
    /// SIGINT (PostgreSQL's fast shutdown).
    Interrupt,
}

/// Asks a process tree a previous daemon recorded to stop, by its exact pid: the signal goes to the process group the
/// pid led, or to the process alone if the group is gone. It only asks; [`kill_recorded`] is for one that does not
/// go. On Windows this says `Unsupported` (a dead daemon's Job objects already ended its trees). A pid that is not
/// there is not an error.
pub fn ask_recorded(pid: u32, ask: Ask) -> io::Result<()> {
    if pid == 0 {
        return Ok(());
    }
    imp::ask_recorded(pid, ask)
}

/// Asks the process with this exact pid to stop: SIGTERM on Unix (how `doze down` stops a daemon, as Go's `Stop` did). On
/// Windows a process on another console cannot be sent CTRL_BREAK, so this says `Unsupported` and the caller decides
/// (a daemon's Job objects end its engines when it is terminated). A pid that is not there is not an error.
pub fn ask_to_stop(pid: u32) -> io::Result<()> {
    if pid == 0 {
        return Ok(());
    }
    imp::ask_to_stop(pid)
}

/// How a process ended, in Go's words (the journal and `status` show them): "exited with status 1", or for a
/// signal "exited: signal: killed".
pub fn exit_text(status: &ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exited with status {code}"),
        None => format!("exited: {}", imp::signal_text(status)),
    }
}

/// The code a shell gives for how a command ended: its own code, or 128 plus the signal that ended it (Ctrl-C: 130), so a
/// command that `doze run` or `doze connect` waited for ends doze the way it ended itself. 1 when neither is known.
pub fn exit_code(status: &ExitStatus) -> u8 {
    status
        .code()
        .or_else(|| imp::signal(status).map(|s| 128 + s))
        .and_then(|c| u8::try_from(c).ok())
        .unwrap_or(1)
}

/// How a short command (a step, a hook) failed, in the words of Go's `exec.ExitError`, which reach `last_error` and the
/// journal: "exit status 1", or "signal: killed".
pub fn exit_error(status: &ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit status {code}"),
        None => imp::signal_text(status),
    }
}

/// Whether the system ends a tree's leader when doze dies, with no sweep needed for it: Linux (`PR_SET_PDEATHSIG`) and
/// Windows (the Job object) do; macOS cannot.
pub fn leader_dies_with_parent() -> bool {
    cfg!(any(target_os = "linux", windows))
}

#[cfg(unix)]
mod imp {
    use rustix::io::Errno;
    use rustix::process::{Pid, Signal, kill_process, kill_process_group, test_kill_process};
    use std::os::unix::process::ExitStatusExt;

    pub(super) fn ask_to_stop(pid: u32) -> std::io::Result<()> {
        let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            return Ok(());
        };
        match kill_process(pid, Signal::TERM) {
            Ok(()) | Err(Errno::SRCH) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub(super) fn alive(pid: u32) -> bool {
        let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            return false;
        };
        match test_kill_process(pid) {
            Ok(()) => true,
            Err(e) => e == Errno::PERM,
        }
    }

    pub(super) fn alive_own(pid: u32) -> bool {
        i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .is_some_and(|pid| test_kill_process(pid).is_ok())
    }

    pub(super) fn terminate(pid: u32) -> std::io::Result<()> {
        let pid = i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        kill_process(pid, Signal::TERM).map_err(std::io::Error::from)
    }

    pub(super) fn kill(pid: u32) -> std::io::Result<()> {
        let pid = i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        kill_process(pid, Signal::KILL).map_err(std::io::Error::from)
    }

    pub(super) fn open_files_limit() -> Option<u64> {
        rustix::process::getrlimit(rustix::process::Resource::Nofile).current
    }

    pub(super) fn uid() -> u32 {
        rustix::process::getuid().as_raw()
    }

    pub(super) fn group_alive(pid: u32) -> bool {
        let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            return false;
        };
        match rustix::process::test_kill_process_group(pid) {
            Ok(()) => true,
            Err(e) => e == Errno::PERM,
        }
    }

    pub(super) fn leads_own_group(pid: u32) -> bool {
        let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            return false;
        };
        rustix::process::getpgid(Some(pid)).is_ok_and(|g| g == pid)
    }

    pub(super) fn kill_recorded(pid: u32) -> std::io::Result<()> {
        signal_recorded(pid, Signal::KILL)
    }

    pub(super) fn ask_recorded(pid: u32, ask: super::Ask) -> std::io::Result<()> {
        let sig = match ask {
            super::Ask::Terminate => Signal::TERM,
            super::Ask::Interrupt => Signal::INT,
        };
        signal_recorded(pid, sig)
    }

    /// `sig` to the group `pid` led, or to `pid` alone when there is no such group.
    fn signal_recorded(pid: u32, sig: Signal) -> std::io::Result<()> {
        let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            return Ok(());
        };
        match kill_process_group(pid, sig) {
            Ok(()) => Ok(()),
            Err(Errno::SRCH) => match kill_process(pid, sig) {
                Ok(()) | Err(Errno::SRCH) => Ok(()),
                Err(e) => Err(e.into()),
            },
            Err(e) => Err(e.into()),
        }
    }

    pub(super) fn signal(status: &std::process::ExitStatus) -> Option<i32> {
        status.signal()
    }

    /// Go's `syscall.Signal.String()` for the signals a supervised process meets; others by number.
    pub(super) fn signal_text(status: &std::process::ExitStatus) -> String {
        let Some(sig) = status.signal() else {
            return "unknown".into();
        };
        let word = match sig {
            1 => "hangup",
            2 => "interrupt",
            3 => "quit",
            6 if cfg!(target_os = "macos") => "abort trap",
            6 => "aborted",
            9 => "killed",
            11 => "segmentation fault",
            13 => "broken pipe",
            15 => "terminated",
            n => return format!("signal: signal {n}"),
        };
        format!("signal: {word}")
    }
}

#[cfg(windows)]
mod imp {
    #![allow(unsafe_code)]
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        TerminateProcess,
    };

    pub(super) fn alive(pid: u32) -> bool {
        // SAFETY: OpenProcess takes plain values and returns a handle or null; no pointers are passed.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            // Access denied still means it exists (another user's, elevated); no such pid means it does not.
            return std::io::Error::last_os_error().raw_os_error() == Some(5);
        }
        let mut code: u32 = 0;
        // SAFETY: `handle` is a valid process handle from OpenProcess and `code` is a live local the call writes.
        let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
        // SAFETY: `handle` was opened above and is closed exactly once.
        unsafe { CloseHandle(handle) };
        ok != 0 && code == u32::try_from(STILL_ACTIVE).unwrap_or(259)
    }

    /// A process another user owns cannot be opened for its exit code (access denied), so `alive`'s second half is
    /// exactly "ours".
    pub(super) fn alive_own(pid: u32) -> bool {
        // SAFETY: OpenProcess takes plain values and returns a handle or null; no pointers are passed.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return false;
        }
        // SAFETY: `handle` was opened above and is closed exactly once.
        unsafe { CloseHandle(handle) };
        alive(pid)
    }

    pub(super) fn terminate(_: u32) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub(super) fn kill(_: u32) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub(super) fn open_files_limit() -> Option<u64> {
        None
    }

    pub(super) fn uid() -> u32 {
        0
    }

    pub(super) fn group_alive(_pid: u32) -> bool {
        // A tree's Job object ended every member when the daemon that held it died.
        false
    }

    pub(super) fn leads_own_group(_pid: u32) -> bool {
        false
    }

    pub(super) fn ask_to_stop(_pid: u32) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub(super) fn ask_recorded(_pid: u32, _ask: super::Ask) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    pub(super) fn kill_recorded(pid: u32) -> std::io::Result<()> {
        // SAFETY: OpenProcess takes plain values and returns a handle or null; no pointers are passed.
        let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
        if handle.is_null() {
            // Gone already (invalid parameter) is not an error for a sweep.
            return Ok(());
        }
        // SAFETY: `handle` is a live process handle opened with PROCESS_TERMINATE.
        let ok = unsafe { TerminateProcess(handle, 1) };
        let err = (ok == 0).then(std::io::Error::last_os_error);
        // SAFETY: `handle` was opened above and is closed exactly once.
        unsafe { CloseHandle(handle) };
        match err {
            // An exited process whose pid some handle still reserves refuses TerminateProcess: it is gone all the same.
            Some(_) if !alive(pid) => Ok(()),
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    pub(super) fn signal(_status: &std::process::ExitStatus) -> Option<i32> {
        None
    }

    pub(super) fn signal_text(_status: &std::process::ExitStatus) -> String {
        // Windows exits always carry a code; this is only reached for a status std could not read.
        "unknown".into()
    }
}

#[cfg(target_os = "linux")]
mod start {
    use std::time::{Duration, SystemTime};

    /// Field 22 of `/proc/<pid>/stat`: the clock ticks from the boot to its start, and how many make a second.
    fn ticks(pid: u32) -> Option<(u64, u64)> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let after = stat.rsplit_once(')')?.1;
        let ticks = after.split_whitespace().nth(19)?.parse().ok()?;
        Some((ticks, rustix::param::clock_ticks_per_second().max(1)))
    }

    /// By the clock those ticks are of. `btime` has whole seconds: with it a start can seem to be two seconds earlier.
    pub(super) fn age(pid: u32) -> Option<Duration> {
        let (ticks, hz) = ticks(pid)?;
        let at = Duration::from_secs(ticks / hz)
            + Duration::from_secs(ticks % hz) / u32::try_from(hz).ok()?;
        let now = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
        Some(Duration::try_from(now).ok()?.saturating_sub(at))
    }

    /// Those ticks plus `btime` of `/proc/stat`.
    pub(super) fn started_at(pid: u32) -> Option<SystemTime> {
        let (ticks, hz) = ticks(pid)?;
        let boot = std::fs::read_to_string("/proc/stat").ok()?;
        let btime: u64 = boot
            .lines()
            .find_map(|l| l.strip_prefix("btime "))?
            .trim()
            .parse()
            .ok()?;
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(btime + ticks / hz))
    }
}

#[cfg(target_os = "macos")]
mod start {
    use std::time::{Duration, SystemTime};

    /// The start the kernel recorded at the spawn.
    pub(super) fn started_at(pid: u32) -> Option<SystemTime> {
        let secs = crate::identity::started_secs(pid)?;
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))
    }

    pub(super) fn age(pid: u32) -> Option<Duration> {
        let at = crate::identity::started(pid)?;
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        Some(now.ok()?.saturating_sub(at))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod start {
    pub(super) fn started_at(_pid: u32) -> Option<std::time::SystemTime> {
        None
    }

    pub(super) fn age(_pid: u32) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_alive_and_an_exited_child_is_not() {
        assert!(alive(std::process::id()));
        assert!(!alive(0));
        let mut child = std::process::Command::new(std::env::current_exe().unwrap_or_default())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn();
        if let Ok(c) = child.as_mut() {
            let pid = c.id();
            let _ = c.wait();
            assert!(!alive(pid), "a reaped child is gone");
            assert!(kill_recorded(pid).is_ok(), "a gone pid is not an error");
        }
    }

    #[test]
    fn this_process_started_a_moment_ago() {
        if !sweep_needed() {
            return;
        }
        let t = started_at(std::process::id());
        let age = t.and_then(|t| std::time::SystemTime::now().duration_since(t).ok());
        assert!(age.is_some_and(|a| a.as_secs() < 600), "{age:?}");
        assert!(started_at(0).is_none());
    }

    /// At any part of a second: one that is counted in whole seconds is wrong at most of them.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_program_is_as_old_as_it_was_started_ago() {
        assert!(age(0).is_none());
        for _ in 0..6 {
            let before = std::time::Instant::now();
            let mut c = std::process::Command::new("/bin/sleep")
                .arg("30")
                .spawn()
                .unwrap();
            let after = std::time::Instant::now();
            std::thread::sleep(Duration::from_millis(170));
            let least = after.elapsed();
            let age = age(c.id());
            let most = before.elapsed();
            c.kill().unwrap();
            c.wait().unwrap();
            let age = age.unwrap();
            assert!(age + AGE_WITHIN >= least, "{age:?}, at least {least:?}");
            assert!(age <= most + AGE_WITHIN, "{age:?}, at most {most:?}");
        }
    }

    #[test]
    fn exit_text_uses_gos_words() {
        let ok = std::process::Command::new(std::env::current_exe().unwrap_or_default())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .status();
        if let Ok(st) = ok {
            assert_eq!(exit_text(&st), "exited with status 0");
            assert_eq!(exit_error(&st), "exit status 0");
        }
    }
}
