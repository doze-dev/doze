//! FSEvents: one stream for all the folders, handed over on a queue of its own.
// The calls of CoreServices, CoreFoundation and libdispatch: each unsafe block below does one thing and says why it may.
#![allow(unsafe_code)]

use super::{Tell, Told};
use doze_order::Order;
use std::ffi::{CStr, OsStr, c_char, c_double, c_long, c_uchar, c_uint, c_void};
use std::fmt;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;

/// How long the system gathers changes before it hands over the next ones, in seconds. The first after a quiet time
/// come at once.
const GATHER: c_double = 0.04;

type Stream = *mut c_void;
type Queue = *mut c_void;
type CfRef = *const c_void;

type Callback = extern "C" fn(
    stream: *const c_void,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const c_uint,
    ids: *const u64,
);

/// `FSEventStreamContext`.
#[repr(C)]
struct Context {
    version: c_long,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    describe: *const c_void,
}

// kFSEventStreamEventIdSinceNow
const SINCE_NOW: u64 = u64::MAX;
// kFSEventStreamCreateFlagNoDefer | WatchRoot | FileEvents
const HOW: c_uint = 0x02 | 0x04 | 0x10;
// kFSEventStreamEventFlagMustScanSubDirs | UserDropped | KernelDropped | EventIdsWrapped | RootChanged | Mount | Unmount
const LOST: c_uint = 0x01 | 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80;
// kFSEventStreamEventFlagItemIsDir
const IS_FOLDER: c_uint = 0x0002_0000;

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventStreamCreate(
        allocator: CfRef,
        callback: Callback,
        context: *const Context,
        paths: CfRef,
        since: u64,
        latency: c_double,
        flags: c_uint,
    ) -> Stream;
    fn FSEventStreamSetDispatchQueue(stream: Stream, queue: Queue);
    fn FSEventStreamStart(stream: Stream) -> c_uchar;
    fn FSEventStreamStop(stream: Stream);
    fn FSEventStreamInvalidate(stream: Stream);
    fn FSEventStreamRelease(stream: Stream);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFStringCreateWithFileSystemRepresentation(allocator: CfRef, path: *const c_char) -> CfRef;
    fn CFArrayCreate(
        allocator: CfRef,
        values: *const CfRef,
        count: c_long,
        callbacks: *const c_void,
    ) -> CfRef;
    fn CFRelease(what: CfRef);
}

// In libSystem, which every program links.
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Queue;
    fn dispatch_sync_f(queue: Queue, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(what: Queue);
}

pub(super) struct Notice {
    tell: Tell,
    /// What the stream covers.
    tops: Vec<PathBuf>,
    open: Option<Open>,
}

impl fmt::Debug for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notice").field("tops", &self.tops).finish()
    }
}

impl Notice {
    #[allow(clippy::unnecessary_wraps)] // WHY: the same shape as on Linux, where it can fail
    pub(super) fn new(tell: Tell) -> io::Result<Notice> {
        Ok(Notice {
            tell,
            tops: Vec::new(),
            open: None,
        })
    }

    pub(super) fn cover(&mut self, tops: &[PathBuf], _: &[PathBuf]) -> io::Result<bool> {
        let tops = highest(tops);
        if tops == self.tops {
            return Ok(false);
        }
        // The new one before the old one goes, so that no moment is without.
        let open = if tops.is_empty() {
            None
        } else {
            Some(Open::new(&tops, self.tell.clone())?)
        };
        self.open = open;
        self.tops = tops;
        Ok(true)
    }
}

/// `tops` without those that are in another, each once, in order.
fn highest(tops: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for t in tops {
        if !out.iter().any(|o| t.starts_with(o)) {
            out.retain(|o| !o.starts_with(t));
            out.push(t.clone());
        }
    }
    out.order();
    out
}

/// A stream that runs.
struct Open {
    stream: Stream,
    queue: Queue,
    /// What the callback is given, from [`Box::into_raw`].
    tell: *mut Tell,
}

// SAFETY: a stream and a queue may be used from any thread, one at a time, which owning them gives; `Tell` is `Send`
// and `Sync`.
unsafe impl Send for Open {}

impl Open {
    fn new(tops: &[PathBuf], tell: Tell) -> io::Result<Open> {
        let paths = list(tops)?;
        // SAFETY: the label ends with a 0; a null attribute asks for a queue that does one thing after another.
        let queue = unsafe { dispatch_queue_create(c"doze.notice".as_ptr(), ptr::null()) };
        let tell = Box::into_raw(Box::new(tell));
        let context = Context {
            version: 0,
            info: tell.cast(),
            retain: ptr::null(),
            release: ptr::null(),
            describe: ptr::null(),
        };
        // SAFETY: `paths` is an array of strings and `context` a live one, both copied or kept by the stream; what
        // `info` points at lives until the stream is gone (`Drop`).
        let stream = unsafe {
            FSEventStreamCreate(
                ptr::null(),
                handed,
                &raw const context,
                paths,
                SINCE_NOW,
                GATHER,
                HOW,
            )
        };
        // SAFETY: made above and owned here; the stream keeps its own.
        unsafe { CFRelease(paths) };
        let mut open = Open {
            stream,
            queue,
            tell,
        };
        if stream.is_null() {
            return Err(io::Error::other("macOS gave no stream of changes"));
        }
        // SAFETY: a stream that was not started yet, and a live queue.
        unsafe { FSEventStreamSetDispatchQueue(stream, queue) };
        // SAFETY: the stream has its queue.
        if unsafe { FSEventStreamStart(stream) } == 0 {
            // One that did not start is not to be stopped.
            open.let_go();
            return Err(io::Error::other(
                "macOS did not start the stream of changes",
            ));
        }
        Ok(open)
    }

    /// The stream is taken off its queue and given back.
    fn let_go(&mut self) {
        if self.stream.is_null() {
            return;
        }
        // SAFETY: a live stream that is on a queue.
        unsafe { FSEventStreamInvalidate(self.stream) };
        // SAFETY: made by `FSEventStreamCreate` and owned here; it is not used again.
        unsafe { FSEventStreamRelease(self.stream) };
        self.stream = ptr::null_mut();
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if !self.stream.is_null() {
            // SAFETY: a stream that was started.
            unsafe { FSEventStreamStop(self.stream) };
        }
        self.let_go();
        // SAFETY: a live queue, and not the one this runs on: only `handed` runs there. Once this is done, so is the last
        // call of it.
        unsafe { dispatch_sync_f(self.queue, ptr::null_mut(), nothing) };
        // SAFETY: made by `dispatch_queue_create` and owned here.
        unsafe { dispatch_release(self.queue) };
        // SAFETY: from `Box::into_raw`, freed once; nobody calls `handed` with it any more.
        drop(unsafe { Box::from_raw(self.tell) });
    }
}

extern "C" fn nothing(_: *mut c_void) {}

/// `tops` as an array of strings, to be released by the caller.
fn list(tops: &[PathBuf]) -> io::Result<CfRef> {
    let mut strings: Vec<CfRef> = Vec::new();
    for t in tops {
        let c = std::ffi::CString::new(t.as_os_str().as_bytes())?;
        // SAFETY: a path that ends with a 0.
        let s = unsafe { CFStringCreateWithFileSystemRepresentation(ptr::null(), c.as_ptr()) };
        if !s.is_null() {
            strings.push(s);
        }
    }
    let count = c_long::try_from(strings.len()).unwrap_or(0);
    // SAFETY: `strings` holds `count` strings; with these callbacks the array keeps each of them.
    let array = unsafe {
        CFArrayCreate(
            ptr::null(),
            strings.as_ptr(),
            count,
            &raw const kCFTypeArrayCallBacks,
        )
    };
    for s in strings {
        // SAFETY: made above and owned here; the array has its own.
        unsafe { CFRelease(s) };
    }
    if array.is_null() {
        return Err(io::Error::other("no list of folders"));
    }
    Ok(array)
}

extern "C" fn handed(
    _: *const c_void,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const c_uint,
    _: *const u64,
) {
    // SAFETY: `info` is the `Tell` of `Open::new`, which is freed only after the last call of this.
    let tell = unsafe { &*info.cast::<Tell>() };
    // SAFETY: without kFSEventStreamCreateFlagUseCFTypes `paths` is an array of `count` C strings.
    let paths = unsafe { std::slice::from_raw_parts(paths.cast::<*const c_char>(), count) };
    // SAFETY: `flags` has `count` entries.
    let flags = unsafe { std::slice::from_raw_parts(flags, count) };
    for (path, flags) in paths.iter().zip(flags) {
        if flags & LOST != 0 {
            tell(Told::Anything);
            continue;
        }
        // SAFETY: each is a string that ends with a 0 and lives for this call.
        let path = unsafe { CStr::from_ptr(*path) };
        let path = Path::new(OsStr::from_bytes(path.to_bytes()));
        if flags & IS_FOLDER != 0 {
            tell(Told::Folder(path));
        } else {
            tell(Told::File(path));
        }
    }
}

/// Whether `at` is on a disk of another machine, which does not tell of what is changed there.
pub(super) fn untold(at: &Path) -> bool {
    let Ok(s) = rustix::fs::statfs(at) else {
        return false;
    };
    s.f_flags & u32::try_from(libc::MNT_LOCAL).unwrap_or(0) == 0
}
