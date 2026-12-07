//! What this process costs: its memory as the system counts it against the machine, and the CPU time it has used.
//! One reading is a syscall or two, for a status line that says "Doze 142 MB · 0.3% CPU"; the caller turns two CPU
//! times a moment apart into a share of a core.
//!
//! Memory is macOS's phys_footprint (`proc_pid_rusage`, what Activity Monitor's Memory column shows: resident pages
//! plus compressed ones, less what is shared and clean) and Linux's resident set (`/proc/self/statm`). Elsewhere it
//! is not known. CPU time is `CLOCK_PROCESS_CPUTIME_ID` on Unix (user and system, every thread).

use std::time::Duration;

/// One reading of this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    /// Bytes this process holds of the machine's memory, when the system says.
    pub footprint: Option<u64>,
    /// CPU time used so far, every thread, user and system.
    pub cpu: Duration,
}

/// This process now.
#[must_use]
pub fn self_usage() -> Usage {
    Usage {
        footprint: imp::footprint(),
        cpu: cpu(),
    }
}

/// The share of one core used between two readings `wall` apart, in percent.
#[must_use]
pub fn cpu_percent(before: &Usage, after: &Usage, wall: Duration) -> f64 {
    if wall.is_zero() {
        return 0.0;
    }
    let used = after.cpu.saturating_sub(before.cpu);
    used.as_secs_f64() / wall.as_secs_f64() * 100.0
}

#[cfg(unix)]
fn cpu() -> Duration {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    let secs = u64::try_from(t.tv_sec).unwrap_or(0);
    let nanos = u32::try_from(t.tv_nsec).unwrap_or(0);
    Duration::new(secs, nanos)
}

#[cfg(not(unix))]
fn cpu() -> Duration {
    Duration::ZERO
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // proc_pid_rusage: the one block below says why it is sound
mod imp {
    pub(super) fn footprint() -> Option<u64> {
        let pid = libc::c_int::try_from(std::process::id()).ok()?;
        let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
        // SAFETY: `info` is a writable rusage_info_v2, the struct RUSAGE_INFO_V2 asks the kernel to fill, and lives
        // for the call; the pid is this process's own.
        let r =
            unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, info.as_mut_ptr().cast()) };
        if r != 0 {
            return None;
        }
        // SAFETY: the call returned 0, so the kernel filled the struct (and it was zeroed before).
        let info = unsafe { info.assume_init() };
        Some(info.ri_phys_footprint)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    pub(super) fn footprint() -> Option<u64> {
        let s = std::fs::read_to_string("/proc/self/statm").ok()?;
        super::statm(&s, rustix::param::page_size())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    pub(super) fn footprint() -> Option<u64> {
        None
    }
}

/// `/proc/self/statm`'s resident pages (its second field), in bytes.
#[cfg(any(target_os = "linux", test))]
fn statm(s: &str, page: usize) -> Option<u64> {
    let pages: u64 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages.saturating_mul(u64::try_from(page).ok()?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn statm_is_resident_pages_in_bytes() {
        assert_eq!(statm("1000 250 80 1 0 300 0\n", 4096), Some(250 * 4096));
        assert_eq!(statm("1000", 4096), None);
        assert_eq!(statm("a b", 4096), None);
    }

    #[test]
    fn this_process_is_read_and_its_cpu_time_moves_with_work() {
        let a = self_usage();
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            assert!(a.footprint.unwrap() > 0, "{a:?}");
        }
        let start = std::time::Instant::now();
        let mut x = 0u64;
        while start.elapsed() < Duration::from_millis(60) {
            x = std::hint::black_box(x.wrapping_add(1));
        }
        let b = self_usage();
        if cfg!(unix) {
            assert!(b.cpu > a.cpu, "{a:?} then {b:?}");
            let p = cpu_percent(&a, &b, start.elapsed());
            assert!(p > 10.0 && p < 1000.0, "{p}");
        }
        assert!(cpu_percent(&a, &b, Duration::ZERO).abs() < f64::EPSILON);
    }
}
