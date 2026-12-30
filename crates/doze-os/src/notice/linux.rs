//! inotify: one watch for each folder, read by a task of the runtime.

use super::{Tell, Told};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

/// What of a folder is asked for. `CLOSE_WRITE` and not `MODIFY`: a program that writes its log beside the sources would
/// wake doze with each line. `ATTRIB` is for a modification time that is set by itself.
const ASKED: WatchFlags = WatchFlags::CREATE
    .union(WatchFlags::DELETE)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::CLOSE_WRITE)
    .union(WatchFlags::ATTRIB)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF)
    .union(WatchFlags::ONLYDIR);

/// The watched folders, by the number the kernel gave each.
type Folders = Arc<Mutex<BTreeMap<i32, PathBuf>>>;

pub(super) struct Notice {
    fd: Arc<AsyncFd<OwnedFd>>,
    folders: Folders,
    reads: tokio::task::JoinHandle<()>,
}

impl fmt::Debug for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notice").finish_non_exhaustive()
    }
}

impl Drop for Notice {
    fn drop(&mut self) {
        self.reads.abort();
    }
}

fn lock(folders: &Folders) -> MutexGuard<'_, BTreeMap<i32, PathBuf>> {
    folders.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `e` with the setting that is behind it, where there is one.
fn said(e: Errno) -> io::Error {
    match e {
        Errno::NOSPC => {
            io::Error::other("Linux has no watch left to give (fs.inotify.max_user_watches)")
        }
        Errno::MFILE => {
            io::Error::other("Linux has no watcher left to give (fs.inotify.max_user_instances)")
        }
        e => e.into(),
    }
}

impl Notice {
    pub(super) fn new(tell: Tell) -> io::Result<Notice> {
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).map_err(said)?;
        // SAFETY: the `OwnedFd` is given away here and is open, the same one, until the `AsyncFd` is dropped.
        #[allow(unsafe_code)]
        let fd = unsafe { AsyncFd::register_with_interest(fd, Interest::READABLE) }?;
        let fd = Arc::new(fd);
        let folders = Folders::default();
        let reads = crate::task::spawn(read(fd.clone(), folders.clone(), tell));
        Ok(Notice { fd, folders, reads })
    }

    pub(super) fn cover(&mut self, tops: &[PathBuf], under: &[PathBuf]) -> io::Result<bool> {
        let fd = self.fd.get_ref();
        // Held throughout: what the kernel says of a folder that was just added waits until its path is known.
        let mut folders = lock(&self.folders);
        let mut now = BTreeMap::new();
        let mut added = false;
        for at in tops.iter().chain(under) {
            // Asked for again each time: a folder that another one took the place of is another folder.
            match inotify::add_watch(fd, at, ASKED) {
                Ok(wd) => {
                    added |= !folders.contains_key(&wd);
                    now.insert(wd, at.clone());
                }
                Err(Errno::NOENT | Errno::NOTDIR | Errno::ACCESS) => {}
                Err(e) => return Err(said(e)),
            }
        }
        for wd in folders.keys().filter(|wd| !now.contains_key(wd)) {
            // Fails for a folder that was removed, whose watch went with it.
            let _ = inotify::remove_watch(fd, *wd);
        }
        *folders = now;
        Ok(added)
    }
}

async fn read(fd: Arc<AsyncFd<OwnedFd>>, folders: Folders, tell: Tell) {
    // Room for the longest name, many times.
    let mut buf = vec![MaybeUninit::<u8>::uninit(); 8 * 1024];
    loop {
        let Ok(mut ready) = fd.readable().await else {
            return;
        };
        let mut reader = inotify::Reader::new(fd.get_ref(), &mut buf);
        loop {
            match reader.next() {
                Ok(e) => hand_on(&e, &folders, &tell),
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => {
                    ready.clear_ready();
                    break;
                }
                Err(_) => {
                    tell(Told::Anything);
                    return;
                }
            }
        }
    }
}

fn hand_on(e: &inotify::Event<'_>, folders: &Folders, tell: &Tell) {
    let what = e.events();
    if what.contains(ReadFlags::QUEUE_OVERFLOW) {
        return tell(Told::Anything);
    }
    // A folder that is watched no more says so last (`IGNORED`), and is not in the list.
    let Some(at) = lock(folders).get(&e.wd()).cloned() else {
        return;
    };
    match e.file_name() {
        None => tell(Told::Folder(&at)),
        Some(name) => {
            let path = at.join(OsStr::from_bytes(name.to_bytes()));
            if what.contains(ReadFlags::ISDIR) {
                tell(Told::Folder(&path));
            } else {
                tell(Told::File(&path));
            }
        }
    }
}

/// File systems whose other side changes files without this kernel's knowledge: NFS, SMB (three numbers), 9p (a Windows
/// disk in WSL), FUSE (sshfs, a shared folder of a virtual machine).
const FAR: [u32; 6] = [
    0x6969,
    0x517B,
    0xFF53_4D42,
    0xFE53_4D42,
    0x0102_1997,
    0x6573_5546,
];

/// Whether `at` is on a file system that does not tell of all that changes.
pub(super) fn untold(at: &Path) -> bool {
    // The numbers are 32 bits; the field is as wide as a word, signed on some processors.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    rustix::fs::statfs(at).is_ok_and(|s| FAR.contains(&(s.f_type as u32)))
}
