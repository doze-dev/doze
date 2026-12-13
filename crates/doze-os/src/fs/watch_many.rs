//! Waiting for any of several folders to change, in one wait and without a timer: [`Watches`]. The folders need not
//! exist. One that is missing is watched through its nearest folder that does (its making is a change there), and
//! taken up itself once it is made; one that is removed falls back the same way. Where the system cannot notify
//! (see [`super::Watch::notifies`]), a wait only waits out its time.
//!
//! A wake says only that something may have changed: a caller compares what it reads with what it read before. A
//! wake that moves the watch (a folder made, removed or renamed) can lose a change made in the same moment, so the
//! caller reads after each wake, never before.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// A watch on several folders at once.
#[derive(Debug)]
pub struct Watches {
    imp: imp::Watches,
}

impl Watches {
    /// Watches each of `folders` (missing ones through their nearest existing parent). Fails only when the system
    /// cannot make the watch at all.
    pub fn new(folders: &[PathBuf]) -> io::Result<Watches> {
        Ok(Watches {
            imp: imp::Watches::new(folders)?,
        })
    }

    /// Waits until something in one of the folders changes (`true`), or `timeout` passes (`false`). Changes made
    /// while nobody waited are not lost: the next wait returns at once.
    pub fn wait(&mut self, timeout: Duration) -> io::Result<bool> {
        self.imp.wait(timeout)
    }
}

/// The folder watched for `want`: itself when it is one, else its nearest ancestor that is (`/` at worst), and
/// whether that is a stand-in. Only kqueue's watch needs it: elsewhere a wait only waits out its time.
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
fn nearest(want: &std::path::Path) -> (PathBuf, bool) {
    let mut at = want;
    loop {
        if at.is_dir() {
            return (at.to_path_buf(), at != want);
        }
        match at.parent() {
            Some(p) if !p.as_os_str().is_empty() => at = p,
            _ => return (PathBuf::from("/"), true),
        }
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
mod imp {
    use rustix::event::kqueue::{Event, EventFilter, EventFlags, VnodeEvents, kevent, kqueue};
    use rustix::fd::{AsRawFd, OwnedFd, RawFd};
    use rustix::fs::{Mode, OFlags, open};
    use std::io;
    use std::mem::MaybeUninit;
    use std::path::PathBuf;
    use std::time::Duration;

    const GONE: VnodeEvents = VnodeEvents::DELETE.union(VnodeEvents::RENAME);

    /// The queue first: fields drop in order, and the queue must not outlive the folders it watches (`kevent`'s
    /// safety rule). Each folder's descriptor, and whether it stands in for a missing one.
    #[derive(Debug)]
    struct Armed {
        kq: OwnedFd,
        dirs: Vec<(OwnedFd, bool)>,
    }

    #[derive(Debug)]
    pub(super) struct Watches {
        armed: Armed,
        folders: Vec<PathBuf>,
    }

    fn arm(folders: &[PathBuf]) -> io::Result<Armed> {
        let kq = kqueue()?;
        let mut dirs = Vec::new();
        let mut seen = Vec::new();
        for f in folders {
            let (at, stand_in) = super::nearest(f);
            if seen.contains(&at) {
                continue;
            }
            let Ok(dir) = open(
                &at,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            ) else {
                continue;
            };
            let flags = VnodeEvents::WRITE | VnodeEvents::EXTEND | VnodeEvents::ATTRIBUTES | GONE;
            let ev = Event::new(
                EventFilter::Vnode {
                    vnode: dir.as_raw_fd(),
                    flags,
                },
                EventFlags::ADD | EventFlags::CLEAR,
                std::ptr::null_mut(),
            );
            let mut none: [MaybeUninit<Event>; 0] = [];
            // SAFETY: the descriptor the event names is kept in `dirs`, beside the queue, as long as it (`Armed`
            // drops the queue first).
            #[allow(unsafe_code)]
            unsafe {
                kevent(&kq, &[ev], &mut none, Some(Duration::ZERO))?;
            }
            seen.push(at);
            dirs.push((dir, stand_in));
        }
        Ok(Armed { kq, dirs })
    }

    impl Watches {
        pub(super) fn new(folders: &[PathBuf]) -> io::Result<Watches> {
            Ok(Watches {
                armed: arm(folders)?,
                folders: folders.to_vec(),
            })
        }

        pub(super) fn wait(&mut self, timeout: Duration) -> io::Result<bool> {
            let mut got = [const { MaybeUninit::<Event>::uninit() }; 8];
            // SAFETY: no event is added here; each registered names a descriptor in `dirs`, which lives as long as
            // the queue.
            #[allow(unsafe_code)]
            let (events, _) = match unsafe { kevent(&self.armed.kq, &[], &mut got, Some(timeout)) }
            {
                Ok(v) => v,
                Err(rustix::io::Errno::INTR) => return Ok(true),
                Err(e) => return Err(e.into()),
            };
            let stand_ins: Vec<RawFd> = self
                .armed
                .dirs
                .iter()
                .filter(|(_, s)| *s)
                .map(|(d, _)| d.as_raw_fd())
                .collect();
            let moved = events.iter().any(|e| match e.filter() {
                EventFilter::Vnode { vnode, flags } => {
                    flags.intersects(GONE) || stand_ins.contains(&vnode)
                }
                _ => false,
            });
            if moved {
                // A folder went, or one stood in for may have been made: watch what is there now.
                self.armed = arm(&self.folders)?;
            }
            Ok(!events.is_empty())
        }
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)))]
mod imp {
    use std::io;
    use std::path::PathBuf;
    use std::time::Duration;

    #[derive(Debug)]
    pub(super) struct Watches;

    impl Watches {
        pub(super) fn new(_: &[PathBuf]) -> io::Result<Watches> {
            Ok(Watches)
        }

        pub(super) fn wait(&mut self, timeout: Duration) -> io::Result<bool> {
            std::thread::sleep(timeout);
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use std::time::Instant;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("doze-os-watches-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A change in any folder wakes the one wait at once; a quiet wait waits out its time.
    #[test]
    fn a_change_in_any_folder_wakes_the_wait() {
        let d = folder("any");
        let (a, b) = (d.join("a"), d.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut w = Watches::new(&[a.clone(), b.clone()]).unwrap();
        assert!(
            !w.wait(Duration::from_millis(50)).unwrap(),
            "nothing changed"
        );
        if !super::super::Watch::notifies() {
            return;
        }
        for dir in [&a, &b] {
            std::fs::write(dir.join("x.tmp"), "1").unwrap();
            std::fs::rename(dir.join("x.tmp"), dir.join("x")).unwrap();
            let t = Instant::now();
            assert!(w.wait(Duration::from_secs(5)).unwrap(), "{}", dir.display());
            assert!(
                t.elapsed() < Duration::from_secs(1),
                "woken by the change, not the time"
            );
            while w.wait(Duration::from_millis(20)).unwrap() {}
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A folder that is not there yet is watched through its parent, then itself once it is made.
    #[test]
    fn a_missing_folder_is_taken_up_once_made() {
        let d = folder("missing");
        let later = d.join("resolver");
        let mut w = Watches::new(std::slice::from_ref(&later)).unwrap();
        if !super::super::Watch::notifies() {
            return;
        }
        std::fs::create_dir_all(&later).unwrap();
        assert!(
            w.wait(Duration::from_secs(5)).unwrap(),
            "its making is seen"
        );
        while w.wait(Duration::from_millis(20)).unwrap() {}
        std::fs::write(later.join("doze"), "nameserver 127.0.0.1").unwrap();
        let t = Instant::now();
        assert!(
            w.wait(Duration::from_secs(5)).unwrap(),
            "a file made in it is seen"
        );
        assert!(t.elapsed() < Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&d);
    }
}
