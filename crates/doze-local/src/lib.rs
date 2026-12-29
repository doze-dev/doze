//! The daemon's control socket as plain blocking I/O: a Unix socket where the system has them. A client thread reads
//! it with no async runtime. Windows gets a named pipe once the core has one; until then
//! connecting or listening there is an `Unsupported` error, and the types cannot be made.
//!
//! On macOS (27.0) a `read` that goes to sleep on a Unix socket at the instant the socket is shut down, by its peer or
//! by another thread here, is not woken: the end is there, a second read finds it at once, and the first sleeps for
//! ever. The window is about 2 us at the read's start; a limit on the read only makes it late. `poll` missed none in
//! millions. So a [`LocalStream`] never sleeps in a read, only in `poll`, which nothing wakes but bytes, an end or the
//! read's own limit. Whoever reads a Unix socket with blocking calls reads it as one (`LocalStream::from`).

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::time::Duration;

#[cfg(unix)]
use std::os::fd::{AsFd, BorrowedFd};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use rustix::event::{PollFd, PollFlags, Timespec, poll};
#[cfg(unix)]
use rustix::io::Errno;
#[cfg(unix)]
use rustix::net::{RecvFlags, recv};

/// The longest one `poll` of a wait with a limit is asked for: what it takes at once has an end (24 days on macOS).
#[cfg(unix)]
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);

/// The most bytes a local socket's path may have: `sun_path` holds 104 on macOS and 108 on Linux, its closing zero with
/// them.
pub const MAX_PATH: usize = if cfg!(target_os = "macos") { 103 } else { 107 };

/// The length of `path` when no local socket can be there for it. A system without local sockets has no such limit.
#[must_use]
pub fn too_long(path: &Path) -> Option<usize> {
    let len = path.as_os_str().len();
    (cfg!(unix) && len > MAX_PATH).then_some(len)
}

/// Nothing: on a system without a local socket the stream and listener cannot exist.
#[cfg(not(unix))]
#[derive(Debug)]
enum Never {}

/// A connected local socket, read and written with blocking calls.
#[derive(Debug)]
pub struct LocalStream {
    #[cfg(unix)]
    inner: UnixStream,
    #[cfg(not(unix))]
    inner: Never,
}

/// A listening local socket.
#[derive(Debug)]
pub struct LocalListener {
    #[cfg(unix)]
    inner: UnixListener,
    #[cfg(not(unix))]
    inner: Never,
}

/// How long until a call that the system had no memory for is made again.
#[cfg(unix)]
const SHORT: Duration = Duration::from_millis(5);

/// Whether `e` is the system's want of memory for sockets (`ENOBUFS`), which macOS says of a sound connection when much
/// is sent on the whole machine. A read took nothing then, and is made again. Of a write nobody knows how much went: macOS
/// sends a long one in parts, and says this of a later part as of the first. It must not be made again.
#[must_use]
pub fn short_of_memory(e: &io::Error) -> bool {
    #[cfg(unix)]
    {
        Errno::from_io_error(e) == Some(Errno::NOBUFS)
    }
    #[cfg(not(unix))]
    {
        let _ = e;
        false
    }
}

/// Waits a moment for memory; an error once `until` has come.
#[cfg(unix)]
fn for_memory(until: Option<Instant>) -> io::Result<()> {
    if until.is_some_and(|until| Instant::now() >= until) {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    std::thread::sleep(SHORT);
    Ok(())
}

/// What the call `send` on `socket` gives. When the system had no memory for it, nothing more is sent on the connection: what
/// came next would follow a piece of which some may be missing. What the other side says can still be read.
#[cfg(unix)]
pub fn write_once(
    mut socket: &UnixStream,
    send: impl FnOnce(&mut &UnixStream) -> io::Result<usize>,
) -> io::Result<usize> {
    let sent = send(&mut socket);
    if sent.as_ref().is_err_and(short_of_memory) {
        let _ = socket.shutdown(std::net::Shutdown::Write);
    }
    sent
}

/// Waits until `socket` has bytes to read or has ended, or `until` has come: `false` then.
#[cfg(unix)]
fn wait(socket: &UnixStream, until: Option<Instant>) -> io::Result<bool> {
    loop {
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        let bound = left.and_then(|left| Timespec::try_from(left.min(LONGEST)).ok());
        match poll(&mut [PollFd::new(socket, PollFlags::IN)], bound.as_ref()) {
            Ok(0) if left.is_some_and(|left| left <= LONGEST) => return Ok(false),
            Ok(0) | Err(Errno::INTR) => {}
            Ok(_) => return Ok(true),
            Err(e) => return Err(e.into()),
        }
    }
}

/// Reads what is there, or what comes first within `limit`, asked for only when there is nothing.
#[cfg(unix)]
fn read(
    socket: &UnixStream,
    buf: &mut [u8],
    limit: impl FnOnce() -> Option<Duration>,
) -> io::Result<usize> {
    read_by(socket, buf, limit, |buf| {
        recv(socket, buf, RecvFlags::DONTWAIT).map(|(read, _)| read)
    })
}

/// [`read`], by the call `take`, which waits for nothing.
#[cfg(unix)]
fn read_by(
    socket: &UnixStream,
    buf: &mut [u8],
    limit: impl FnOnce() -> Option<Duration>,
    mut take: impl FnMut(&mut [u8]) -> Result<usize, Errno>,
) -> io::Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    let mut limit = Some(limit);
    let mut until = None;
    loop {
        let short = match take(&mut *buf) {
            Ok(read) => return Ok(read),
            Err(Errno::INTR) => continue,
            Err(Errno::WOULDBLOCK) => false,
            Err(Errno::NOBUFS) => true,
            Err(e) => return Err(e.into()),
        };
        if let Some(limit) = limit.take() {
            until = limit().and_then(|limit| Instant::now().checked_add(limit));
        }
        if short {
            for_memory(until)?;
        } else if !wait(socket, until)? {
            return Err(io::ErrorKind::WouldBlock.into());
        }
    }
}

/// Ends one way of a connection. One that has ended already is no error.
#[cfg(unix)]
fn end(socket: &UnixStream, way: Shutdown) -> io::Result<()> {
    match socket.shutdown(way) {
        Err(e) if e.kind() == io::ErrorKind::NotConnected => Ok(()),
        other => other,
    }
}

#[cfg(not(unix))]
fn unsupported(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "{}: this system has no local control socket yet",
            path.display()
        ),
    )
}

impl LocalStream {
    /// Connects to the socket at `path`.
    pub fn connect(path: &Path) -> io::Result<LocalStream> {
        #[cfg(unix)]
        {
            UnixStream::connect(path).map(|inner| LocalStream { inner })
        }
        #[cfg(not(unix))]
        {
            Err(unsupported(path))
        }
    }

    /// A second handle on the same connection: one thread reads while another writes.
    pub fn try_clone(&self) -> io::Result<LocalStream> {
        #[cfg(unix)]
        {
            self.inner.try_clone().map(|inner| LocalStream { inner })
        }
        #[cfg(not(unix))]
        match self.inner {}
    }

    /// Ends the connection, one way or both: the peer reads an end, and a thread that reads here wakes with one.
    ///
    /// Both ways end each by itself: macOS refuses to end them at once (`ENOTCONN`) when either has ended, and a peer that
    /// half-closed first would then see no end for as long as a second handle is open.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        #[cfg(unix)]
        {
            if how != Shutdown::Both {
                return end(&self.inner, how);
            }
            let write = end(&self.inner, Shutdown::Write);
            end(&self.inner, Shutdown::Read).and(write)
        }
        #[cfg(not(unix))]
        {
            let _ = how;
            match self.inner {}
        }
    }

    /// How long a read waits before failing with `WouldBlock` or `TimedOut` (`None`: for ever). It is no error that the peer
    /// has closed: what it said before that is there to be read, and no read waits any more.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        #[cfg(unix)]
        {
            unless_closed(self.inner.set_read_timeout(timeout))
        }
        #[cfg(not(unix))]
        {
            let _ = timeout;
            match self.inner {}
        }
    }

    /// How long a write waits before failing with `WouldBlock` or `TimedOut` (`None`: for ever).
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        #[cfg(unix)]
        {
            unless_closed(self.inner.set_write_timeout(timeout))
        }
        #[cfg(not(unix))]
        {
            let _ = timeout;
            match self.inner {}
        }
    }

    /// A read that waits at most `limit` (`None`: for ever), whatever the read timeout is, and then fails with
    /// `WouldBlock`. What is there already is read with no time left too.
    pub fn read_within(&self, buf: &mut [u8], limit: Option<Duration>) -> io::Result<usize> {
        #[cfg(unix)]
        {
            read(&self.inner, buf, || limit)
        }
        #[cfg(not(unix))]
        {
            let _ = (buf, limit);
            match self.inner {}
        }
    }
}

/// A Unix socket opened or accepted elsewhere, read from now on as every local socket is.
#[cfg(unix)]
impl From<UnixStream> for LocalStream {
    fn from(inner: UnixStream) -> LocalStream {
        LocalStream { inner }
    }
}

#[cfg(unix)]
impl AsFd for LocalStream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.inner.as_fd()
    }
}

impl Read for &LocalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(unix)]
        {
            // A socket that both sides have ended refuses to say its timeout (macOS), and has nothing to wait for.
            read(&self.inner, buf, || {
                self.inner.read_timeout().unwrap_or_default()
            })
        }
        #[cfg(not(unix))]
        {
            let _ = buf;
            match self.inner {}
        }
    }
}

impl Read for LocalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buf)
    }
}

impl Write for &LocalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(unix)]
        {
            write_once(&self.inner, |socket| socket.write(buf))
        }
        #[cfg(not(unix))]
        {
            let _ = buf;
            match self.inner {}
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            (&self.inner).flush()
        }
        #[cfg(not(unix))]
        match self.inner {}
    }
}

impl Write for LocalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self).flush()
    }
}

impl LocalListener {
    /// Listens at `path`, replacing a socket file a previous listener left behind (as the Go daemon does).
    pub fn bind(path: &Path) -> io::Result<LocalListener> {
        #[cfg(unix)]
        {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            UnixListener::bind(path).map(|inner| LocalListener { inner })
        }
        #[cfg(not(unix))]
        {
            Err(unsupported(path))
        }
    }

    /// Waits for the next client.
    pub fn accept(&self) -> io::Result<LocalStream> {
        #[cfg(unix)]
        {
            self.inner.accept().map(|(inner, _)| LocalStream { inner })
        }
        #[cfg(not(unix))]
        match self.inner {}
    }
}

/// macOS refuses to set anything on a socket whose peer has closed (`EINVAL`); a limit of zero, which is refused with no
/// error of the system's, stays an error.
#[cfg(unix)]
fn unless_closed(set: io::Result<()>) -> io::Result<()> {
    const EINVAL: i32 = 22;
    match set {
        Err(e) if cfg!(target_os = "macos") && e.raw_os_error() == Some(EINVAL) => Ok(()),
        set => set,
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// `call`, refused twice for want of memory first.
    fn refused<T>(mut call: impl FnMut() -> T) -> impl FnMut() -> Result<T, Errno> {
        let mut left = 2;
        move || {
            if left > 0 {
                left -= 1;
                return Err(Errno::NOBUFS);
            }
            Ok(call())
        }
    }

    #[test]
    fn a_read_the_system_has_no_memory_for_is_made_again() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        (&ours).write_all(b"abc").unwrap();
        let mut buf = [0; 8];
        let mut there = refused(|| 3);
        let read = read_by(&theirs, &mut buf, || None, |_| there()).unwrap();
        assert_eq!(read, 3);
        theirs.read_exact(&mut buf[..3]).unwrap();
        assert_eq!(&buf[..3], b"abc");
    }

    #[test]
    fn after_a_write_the_system_had_no_memory_for_nothing_more_is_sent() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut ours = LocalStream::from(ours);
        // As macOS does it: some of it went.
        let refused = write_once(&ours.inner, |socket| {
            socket.write_all(b"ab")?;
            Err(Errno::NOBUFS.into())
        });
        assert!(short_of_memory(&refused.unwrap_err()));
        assert!(ours.write(b"abcd").is_err());
        let mut came = Vec::new();
        theirs.read_to_end(&mut came).unwrap();
        assert_eq!(came, b"ab");
        theirs.write_all(b"yes").unwrap();
        assert_eq!(ours.read(&mut [0; 8]).unwrap(), 3);
    }

    #[test]
    fn a_limit_holds_for_a_want_of_memory_too() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let limit = || Some(Duration::from_millis(30));
        let late = read_by(&ours, &mut [0; 8], limit, |_| Err(Errno::NOBUFS)).unwrap_err();
        assert_eq!(late.kind(), io::ErrorKind::WouldBlock);
    }
}
