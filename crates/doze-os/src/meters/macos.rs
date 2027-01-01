//! Reading a process on macOS through libproc: its children (`proc_listchildpids`), its resident memory and CPU time
//! (`proc_pidinfo` with `PROC_PIDTASKINFO`), and its command as `ps -o comm` shows it (the first argument, through
//! `KERN_PROCARGS2`, so a postgres backend that names itself `postgres: checkpointer` is shown so).
// libproc and sysctl calls: each unsafe block below does one thing and carries its SAFETY reason.
#![allow(unsafe_code)]

use super::{Raw, writes_to::FileId};
use std::ffi::{c_int, c_void};
use std::sync::OnceLock;

/// The most children one process is asked for.
const MOST_CHILDREN: usize = 16 * 1024;

/// The most open files one process is asked for.
const MOST_FILES: usize = 64 * 1024;

/// `PROC_PIDFDVNODEINFO`: asks for an [`OpenFile`].
const FILE: c_int = 1;

/// `FWRITE`, in how a file was opened.
const FOR_WRITING: u32 = 2;

/// `struct vnode_fdinfo` of `sys/proc_info.h`: a `proc_fileinfo` and a `vnode_info`.
#[repr(C)]
struct OpenFile {
    flags: u32,
    status: u32,
    offset: i64,
    kind: i32,
    guard: u32,
    vnode: libc::vnode_info,
}

unsafe extern "C" {
    fn proc_pidfdinfo(pid: c_int, fd: c_int, what: c_int, to: *mut c_void, size: c_int) -> c_int;
}

/// The numbers of what `pid` has open that is a file.
fn open_files(pid: c_int) -> Vec<c_int> {
    let one = std::mem::size_of::<libc::proc_fdinfo>();
    let mut buf: Vec<libc::proc_fdinfo> = Vec::with_capacity(256);
    loop {
        let bytes = c_int::try_from(buf.capacity() * one).unwrap_or(c_int::MAX);
        // SAFETY: `buf` has room for `bytes` bytes, and the call writes no more than that.
        let n = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDLISTFDS,
                0,
                buf.as_mut_ptr().cast(),
                bytes,
            )
        };
        let n = usize::try_from(n).unwrap_or(0) / one;
        if n < buf.capacity() || buf.capacity() >= MOST_FILES {
            // SAFETY: the call wrote `n` whole entries, which is no more than there is room for.
            unsafe { buf.set_len(n) };
            let file = |f: &&libc::proc_fdinfo| {
                c_int::try_from(f.proc_fdtype) == Ok(libc::PROX_FDTYPE_VNODE)
            };
            return buf.iter().filter(file).map(|f| f.proc_fd).collect();
        }
        // Full: there may be more.
        buf.reserve(buf.capacity() * 4);
    }
}

/// Reads processes, with one buffer for their arguments.
#[derive(Debug)]
pub(super) struct Reader {
    args: Vec<u8>,
}

impl Reader {
    pub(super) fn new() -> Option<Reader> {
        Some(Reader {
            args: vec![0; argmax()],
        })
    }

    /// The pids whose parent is `pid`.
    pub(crate) fn children(&self, pid: u32) -> Vec<u32> {
        let Ok(ppid) = libc::pid_t::try_from(pid) else {
            return Vec::new();
        };
        let mut buf: Vec<libc::pid_t> = vec![0; 64];
        loop {
            let bytes =
                c_int::try_from(std::mem::size_of_val(buf.as_slice())).unwrap_or(c_int::MAX);
            // SAFETY: `buf` holds `bytes` writable bytes, and the call writes no more than that.
            let n = unsafe { libc::proc_listchildpids(ppid, buf.as_mut_ptr().cast(), bytes) };
            // It answers with how many pids it wrote.
            let Ok(n) = usize::try_from(n) else {
                return Vec::new();
            };
            if n < buf.len() || buf.len() >= MOST_CHILDREN {
                buf.truncate(n);
                return buf
                    .into_iter()
                    .filter_map(|p| u32::try_from(p).ok())
                    .filter(|p| *p != 0)
                    .collect();
            }
            // Full: there may be more.
            buf.resize(buf.len() * 4, 0);
        }
    }

    /// `pid`'s memory, CPU time and command; `None` once it is gone (or not ours to read).
    pub(super) fn read(&mut self, pid: u32) -> Option<Raw> {
        let p = c_int::try_from(pid).ok()?;
        let size = c_int::try_from(std::mem::size_of::<libc::proc_taskinfo>()).ok()?;
        // SAFETY: proc_taskinfo is plain integers, for which all-zero bytes are a value.
        let mut ti: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        // SAFETY: `ti` is a live proc_taskinfo of `size` bytes, and the call writes no more than that.
        let got =
            unsafe { libc::proc_pidinfo(p, libc::PROC_PIDTASKINFO, 0, (&raw mut ti).cast(), size) };
        if got != size {
            return None;
        }
        Some(Raw {
            pid,
            ppid: 0,
            rss: ti.pti_resident_size,
            cpu_ns: nanos(ti.pti_total_user.saturating_add(ti.pti_total_system)),
            cmd: self.command(p).unwrap_or_default(),
        })
    }

    /// The CPU time of `pid` and of those of its children that have ended, in nanoseconds.
    #[allow(clippy::unused_self)] // WHY: the same shape as the Linux reader's
    pub(super) fn spent(&self, pid: u32) -> Option<u64> {
        let p = c_int::try_from(pid).ok()?;
        // SAFETY: rusage_info_v2 is plain integers, for which all-zero bytes are a value.
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a live rusage_info_v2, the struct RUSAGE_INFO_V2 asks the kernel to fill.
        let r = unsafe { libc::proc_pid_rusage(p, libc::RUSAGE_INFO_V2, (&raw mut info).cast()) };
        let own = info.ri_user_time.saturating_add(info.ri_system_time);
        let ended = info
            .ri_child_user_time
            .saturating_add(info.ri_child_system_time);
        (r == 0).then(|| nanos(own.saturating_add(ended)))
    }

    /// The bytes that `pid` wrote to files. `None` too when a child of it has ended, for what that wrote is not known.
    #[allow(clippy::unused_self)] // WHY: the same shape as the Linux reader's
    pub(super) fn wrote(&self, pid: u32) -> Option<u64> {
        let p = c_int::try_from(pid).ok()?;
        // SAFETY: rusage_info_v4 is plain integers, for which all-zero bytes are a value.
        let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a live rusage_info_v4, the struct RUSAGE_INFO_V4 asks the kernel to fill.
        let r = unsafe { libc::proc_pid_rusage(p, libc::RUSAGE_INFO_V4, (&raw mut info).cast()) };
        (r == 0 && info.ri_child_elapsed_abstime == 0).then_some(info.ri_logical_writes)
    }

    /// Hands `to` each file that `pid` has open for writing.
    #[allow(clippy::unused_self)] // WHY: the same shape as the Linux reader's
    pub(super) fn writes_to(&self, pid: u32, to: &mut dyn FnMut(FileId)) {
        let Ok(p) = c_int::try_from(pid) else {
            return;
        };
        for fd in open_files(p) {
            let size = std::mem::size_of::<OpenFile>();
            // SAFETY: OpenFile is plain integers, for which all-zero bytes are a value.
            let mut file: OpenFile = unsafe { std::mem::zeroed() };
            // SAFETY: `file` is a live OpenFile of `size` bytes, and the call writes no more than that.
            let got = unsafe {
                proc_pidfdinfo(
                    p,
                    fd,
                    FILE,
                    (&raw mut file).cast(),
                    size.try_into().unwrap_or(0),
                )
            };
            // One that was closed since is not told of.
            if usize::try_from(got).is_ok_and(|got| got == size) && file.flags & FOR_WRITING != 0 {
                let at = &file.vnode.vi_stat;
                to((at.vst_dev.into(), at.vst_ino));
            }
        }
    }

    fn command(&mut self, pid: c_int) -> Option<String> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut len = self.args.len();
        // SAFETY: `mib` is the three names given, `args` holds `len` writable bytes and `len` is updated to what was
        // written; nothing is set (a null new value of length 0).
        let r = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                self.args.as_mut_ptr().cast(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if r != 0 {
            return None;
        }
        first_arg(self.args.get(..len)?).map(|a| super::command(&a))
    }
}

/// The first argument in what `KERN_PROCARGS2` gives: a count, the executable's path, padding, then the arguments,
/// each ending with a 0. The path when there are no arguments.
fn first_arg(data: &[u8]) -> Option<String> {
    let rest = data.get(std::mem::size_of::<c_int>()..)?;
    let path_end = rest.iter().position(|b| *b == 0)?;
    let path = rest.get(..path_end)?;
    let after = rest.get(path_end..)?;
    let arg = match after.iter().position(|b| *b != 0) {
        Some(start) => {
            let a = after.get(start..)?;
            a.get(..a.iter().position(|b| *b == 0).unwrap_or(a.len()))?
        }
        None => path,
    };
    let arg = if arg.is_empty() { path } else { arg };
    Some(String::from_utf8_lossy(arg).into_owned())
}

/// The kernel's largest argument area, which the buffer for one process's arguments must hold.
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

/// Task times in nanoseconds: libproc gives them in the machine's absolute-time units, which are nanoseconds on Intel
/// and 125/3 of one on Apple silicon.
fn nanos(ticks: u64) -> u64 {
    let (numer, denom) = timebase();
    u64::try_from(u128::from(ticks) * u128::from(numer) / u128::from(denom)).unwrap_or(u64::MAX)
}

#[allow(deprecated)] // libc points at the mach2 crate for this one call; not worth a dependency
fn timebase() -> (u32, u32) {
    static TIMEBASE: OnceLock<(u32, u32)> = OnceLock::new();
    *TIMEBASE.get_or_init(|| {
        let mut info = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: `info` is a live, writable mach_timebase_info.
        let r = unsafe { libc::mach_timebase_info(&raw mut info) };
        if r == 0 && info.numer != 0 && info.denom != 0 {
            (info.numer, info.denom)
        } else {
            (1, 1)
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_first_argument_is_read_after_the_path_and_its_padding() {
        let mut d = 2i32.to_ne_bytes().to_vec();
        d.extend_from_slice(b"/usr/local/bin/postgres\0\0\0\0postgres: checkpointer \0-D\0");
        assert_eq!(first_arg(&d).unwrap(), "postgres: checkpointer ");
        let mut d = 0i32.to_ne_bytes().to_vec();
        d.extend_from_slice(b"/bin/sh\0\0\0");
        assert_eq!(first_arg(&d).unwrap(), "/bin/sh");
        assert!(first_arg(b"\0\0").is_none());
    }

    #[test]
    fn children_and_cpu_time_are_read() {
        let mut kids: Vec<_> = (0..3)
            .map(|_| {
                std::process::Command::new("/bin/sleep")
                    .arg("5")
                    .spawn()
                    .unwrap()
            })
            .collect();
        let mut r = Reader::new().unwrap();
        let me = std::process::id();
        let mut got = r.children(me);
        got.sort_unstable();
        let mut want: Vec<u32> = kids.iter().map(std::process::Child::id).collect();
        want.sort_unstable();
        assert!(
            want.iter().all(|k| got.contains(k)),
            "{got:?} lacks some of {want:?}"
        );
        let k = r.read(want[0]).unwrap();
        assert_eq!(k.cmd, "sleep");
        assert!(k.rss > 0);
        // Spend a known amount of CPU: the total is in nanoseconds, whatever the machine's tick. The spin ends when the meter itself
        // reads 300 ms more, not after 300 ms of the clock: on a loaded machine the thread gets only a share of the wall time (170 ms of
        // CPU in 300 ms was seen at a load of 20). A cap on the wall time keeps a meter that never moves from hanging the test.
        const WANT_NS: u64 = 300_000_000;
        let before = r.read(me).unwrap().cpu_ns;
        let t = std::time::Instant::now();
        let mut x = 0u64;
        let spent = loop {
            for _ in 0..100_000 {
                x = std::hint::black_box(x.wrapping_add(1));
            }
            let spent = r.read(me).unwrap().cpu_ns - before;
            if spent >= WANT_NS {
                break spent;
            }
            assert!(
                t.elapsed() < std::time::Duration::from_secs(10),
                "after {:?} of wall time the process has used {spent} ns of CPU by the meter (wanted {WANT_NS} ns)",
                t.elapsed()
            );
        };
        // A meter reporting nonsense (far more than was spent) is caught here.
        assert!((WANT_NS..3_000_000_000).contains(&spent), "{spent} ns");
        for k in &mut kids {
            let _ = k.kill();
            let _ = k.wait();
        }
    }
}
