//! macOS: what the kernel keeps for a process, read in-process through libproc and sysctl. No program is started
//! to look, so a look costs microseconds and can be made wherever a record is written.
// libproc and sysctl calls: each unsafe block below does one thing and carries its SAFETY reason.
#![allow(unsafe_code)]

use std::ffi::c_int;

/// The most members one group is asked for.
const MOST_MEMBERS: usize = 16 * 1024;

/// What the kernel keeps for `pid` (`proc_pidinfo` with `PROC_PIDTBSDINFO`). `None` once it has exited, reaped or
/// not.
fn info(pid: u32) -> Option<libc::proc_bsdinfo> {
    asked(pid).ok()
}

/// The same, with the system's error number when it says nothing (0 when the question could not be put).
fn asked(pid: u32) -> Result<libc::proc_bsdinfo, i32> {
    let p = c_int::try_from(pid).map_err(|_| 0)?;
    let size = c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).map_err(|_| 0)?;
    // SAFETY: proc_bsdinfo is plain integers and byte arrays, for which all-zero bytes are a value.
    let mut bi: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    // SAFETY: `bi` is a live proc_bsdinfo of `size` bytes, and the call writes no more than that.
    let got =
        unsafe { libc::proc_pidinfo(p, libc::PROC_PIDTBSDINFO, 0, (&raw mut bi).cast(), size) };
    if got == size {
        return Ok(bi);
    }
    Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
}

/// Whether `pid`, which a signal probe or a group's list says is there, has exited and only waits to be reaped:
/// the kernel then says so, or says there is no such process. Any other failure of the look is not knowing, and
/// not knowing is not gone.
pub(crate) fn zombie(pid: u32) -> bool {
    match asked(pid) {
        Ok(bi) => bi.pbi_status == libc::SZOMB,
        Err(errno) => errno == libc::ESRCH,
    }
}

/// Whether `pid` was stopped where it stands (Ctrl-Z) and has not been continued.
pub(crate) fn stopped(pid: u32) -> bool {
    info(pid).is_some_and(|bi| bi.pbi_status == libc::SSTOP)
}

/// The start the kernel recorded at the spawn, to the microsecond: no clock step moves it.
pub(crate) fn mark(pid: u32) -> Option<String> {
    let bi = info(pid)?;
    (bi.pbi_start_tvsec != 0).then(|| format!("{}.{:06}", bi.pbi_start_tvsec, bi.pbi_start_tvusec))
}

/// The start in Unix seconds.
pub(crate) fn started_secs(pid: u32) -> Option<u64> {
    started(pid).map(|at| at.as_secs())
}

/// The start since the Unix epoch, to the microsecond.
pub(crate) fn started(pid: u32) -> Option<std::time::Duration> {
    let bi = info(pid).filter(|bi| bi.pbi_start_tvsec != 0)?;
    let secs = std::time::Duration::from_secs(bi.pbi_start_tvsec);
    Some(secs + std::time::Duration::from_micros(bi.pbi_start_tvusec))
}

/// `kern.boottime`.
pub(crate) fn boot_secs() -> Option<u64> {
    let mut mib = [libc::CTL_KERN, libc::KERN_BOOTTIME];
    let mut at = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut len = std::mem::size_of::<libc::timeval>();
    // SAFETY: `mib` is the two names given, `at` is a writable timeval of `len` bytes; nothing is set.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&raw mut at).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (r == 0)
        .then(|| u64::try_from(at.tv_sec).ok())
        .flatten()
        .filter(|secs| *secs != 0)
}

/// `kern.bootsessionuuid`.
pub(crate) fn boot_id() -> Option<String> {
    let mut id = [0u8; 64];
    let mut len = id.len();
    // SAFETY: the name ends in a NUL, and `id` has the `len` writable bytes that are said; nothing is set.
    let r = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
            id.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    let id = std::ffi::CStr::from_bytes_until_nul(&id).ok()?;
    let id = id.to_str().ok().filter(|id| r == 0 && !id.is_empty())?;
    Some(id.to_owned())
}

/// The live members of group `pgid` (`proc_listpgrppids`, less the zombies it lists).
pub(crate) fn group_members(pgid: u32) -> std::io::Result<Vec<u32>> {
    let group = libc::pid_t::try_from(pgid).map_err(std::io::Error::other)?;
    let mut buf: Vec<libc::pid_t> = vec![0; 64];
    loop {
        let bytes = c_int::try_from(std::mem::size_of_val(buf.as_slice())).unwrap_or(c_int::MAX);
        // SAFETY: `buf` holds `bytes` writable bytes, and the call writes no more than that.
        let n = unsafe { libc::proc_listpgrppids(group, buf.as_mut_ptr().cast(), bytes) };
        // It answers with how many pids it wrote, or -1.
        let n = usize::try_from(n).map_err(|_| std::io::Error::last_os_error())?;
        if n < buf.len() || buf.len() >= MOST_MEMBERS {
            buf.truncate(n);
            return Ok(buf
                .into_iter()
                .filter_map(|p| u32::try_from(p).ok())
                .filter(|p| *p != 0 && !zombie(*p))
                .collect());
        }
        // Full: there may be more.
        buf.resize(buf.len() * 4, 0);
    }
}

/// What `KERN_PROCARGS2` gives for `pid`: a count of arguments, the executable's path, padding, the arguments, then
/// the environment, each string ending with a 0. Only this user's processes can be read, and the kernel leaves the
/// environment out for a program of the system's own.
fn procargs(pid: u32) -> Option<Vec<u8>> {
    let p = c_int::try_from(pid).ok()?;
    let mut buf = vec![0u8; argmax()];
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, p];
    let mut len = buf.len();
    // SAFETY: `mib` is the three names given, `buf` holds `len` writable bytes and `len` is updated to what was
    // written; nothing is set.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 {
        return None;
    }
    buf.truncate(len);
    Some(buf)
}

/// The kernel's largest argument area.
fn argmax() -> usize {
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let mut max: c_int = 0;
    let mut len = std::mem::size_of::<c_int>();
    // SAFETY: `mib` is the two names given, `max` is a writable int of `len` bytes; nothing is set.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&raw mut max).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    match usize::try_from(max) {
        Ok(m) if r == 0 && m > 0 => m,
        _ => 1024 * 1024,
    }
}

/// The strings of one process: its arguments, and its environment.
pub(super) type Strings<'a> = (Vec<&'a [u8]>, Vec<&'a [u8]>);

/// The arguments and the environment in what [`procargs`] read.
pub(super) fn split(data: &[u8]) -> Option<Strings<'_>> {
    let count = data.get(..std::mem::size_of::<c_int>())?;
    let argc = usize::try_from(c_int::from_ne_bytes(count.try_into().ok()?)).ok()?;
    let rest = data.get(std::mem::size_of::<c_int>()..)?;
    let path_end = rest.iter().position(|b| *b == 0)?;
    let after = rest.get(path_end..)?;
    let start = after.iter().position(|b| *b != 0).unwrap_or(after.len());
    let mut strings = after.get(start..)?.split(|b| *b == 0);
    let args: Vec<&[u8]> = strings.by_ref().take(argc).collect();
    // The environment ends at the first empty string.
    let env = strings.take_while(|s| !s.is_empty()).collect();
    Some((args, env))
}

pub(crate) fn arguments(pid: u32) -> Option<Vec<String>> {
    let data = procargs(pid)?;
    let (args, _) = split(&data)?;
    Some(
        args.iter()
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect(),
    )
}

pub(crate) fn command(pid: u32) -> Option<String> {
    Some(arguments(pid)?.join(" "))
}

pub(crate) fn environment(pid: u32) -> Option<Vec<(String, String)>> {
    let data = procargs(pid)?;
    let (_, env) = split(&data)?;
    Some(env.iter().filter_map(|e| super::pair(e)).collect())
}

/// `proc_listpids` for the processes whose effective user is this one (`PROC_UID_ONLY` in `sys/proc_info.h`).
pub(crate) fn own() -> std::io::Result<Vec<u32>> {
    const PROC_UID_ONLY: u32 = 4;
    let me = rustix::process::getuid().as_raw();
    let each = std::mem::size_of::<libc::pid_t>();
    let mut buf: Vec<libc::pid_t> = vec![0; 2048];
    loop {
        let bytes = c_int::try_from(std::mem::size_of_val(buf.as_slice())).unwrap_or(c_int::MAX);
        // SAFETY: `buf` holds `bytes` writable bytes, and the call writes no more than that.
        let n = unsafe { libc::proc_listpids(PROC_UID_ONLY, me, buf.as_mut_ptr().cast(), bytes) };
        // It answers with how many bytes it wrote; 0 when it could not look.
        let n = usize::try_from(n).unwrap_or(0) / each;
        if n == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if n < buf.len() || buf.len() >= MOST_MEMBERS * 4 {
            buf.truncate(n);
            return Ok(buf
                .into_iter()
                .filter_map(|p| u32::try_from(p).ok())
                .filter(|p| *p != 0 && !zombie(*p))
                .collect());
        }
        // Full: there may be more.
        buf.resize(buf.len() * 4, 0);
    }
}

pub(crate) fn carries(pid: u32, entry: &str) -> Option<bool> {
    let data = procargs(pid)?;
    let (_, env) = split(&data)?;
    Some(env.contains(&entry.as_bytes()))
}
