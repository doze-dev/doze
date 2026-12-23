//! Dialing an engine's backend: a Unix socket where the system has them, loopback TCP everywhere, behind one stream
//! type, so a module that asks its engine something (`INFO`, a health check) and the core that dials a backend never
//! branch on the operating system themselves.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
#[cfg(unix)]
use tokio::net::UnixStream;

/// A connected stream to a backend.
#[derive(Debug)]
pub enum Stream {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(UnixStream),
}

/// Connects to a Unix socket. Where there are none (Windows), an `Unsupported` error: the host grants such systems
/// TCP backends (PLAN.md D13), so this is only met by a caller that ignored the grant.
pub async fn connect_unix(path: &str) -> io::Result<Stream> {
    #[cfg(unix)]
    {
        UnixStream::connect(path).await.map(Stream::Unix)
    }
    #[cfg(not(unix))]
    {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("{path}: this system has no Unix sockets"),
        ))
    }
}

/// Connects to `host:port`.
pub async fn connect_tcp(addr: &str) -> io::Result<Stream> {
    TcpStream::connect(addr).await.map(Stream::Tcp)
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_flush(cx),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

/// Turns TCP keepalive on for a client connection (probes after 15 s idle, Go's listener default), so a client that
/// vanishes without closing (a laptop asleep, a dropped network) is noticed and what it held is let go. Unix only for
/// now: on Windows the connection keeps the system's defaults.
pub fn keepalive(conn: &std::net::TcpStream) -> io::Result<()> {
    #[cfg(unix)]
    {
        rustix::net::sockopt::set_socket_keepalive(conn, true)?;
        rustix::net::sockopt::set_tcp_keepidle(conn, std::time::Duration::from_secs(15))?;
    }
    #[cfg(not(unix))]
    let _ = conn;
    Ok(())
}

/// What a look at a Unix socket found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    /// Nothing accepts there: the system said no socket is there, or that nobody listens on it.
    Nobody,
    /// Something listens there, by its pid where the system says whose socket it is. A look that could not be
    /// made counts as this too: not knowing is never "nobody".
    Somebody(Option<u32>),
}

/// Whether something listens at the Unix socket `path`. It never waits: the connection is tried without blocking,
/// and a listener whose queue is full (which would hold a connection waiting) counts as somebody. Only the
/// system's own "nothing there" or "refused" is nobody; a look that fails any other way (no descriptor left, a
/// path that cannot be looked at) is somebody unknown. The pid is read only inside a runtime. The socket it looks
/// through is closed in any program this process starts meanwhile.
///
/// # Errors
/// `path` cannot be a Unix socket's address at all (it is longer than the system's limit, or holds a NUL): nothing
/// listens there by that path, and nothing can be bound there either.
#[cfg(unix)]
pub fn unix_listener(path: &std::path::Path) -> std::io::Result<Listener> {
    use rustix::io::{Errno, FdFlags, fcntl_setfd, ioctl_fionbio};
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, connect, socket};
    let addr = SocketAddrUnix::new(path).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "{} cannot be a Unix socket's path ({e}): it is {} bytes, and the system takes about 100",
                path.display(),
                path.as_os_str().len()
            ),
        )
    })?;
    let Ok(fd) = socket(AddressFamily::UNIX, SocketType::STREAM, None) else {
        return Ok(Listener::Somebody(None));
    };
    if fcntl_setfd(&fd, FdFlags::CLOEXEC).is_err() || ioctl_fionbio(&fd, true).is_err() {
        return Ok(Listener::Somebody(None));
    }
    Ok(match connect(&fd, &addr) {
        Ok(()) => Listener::Somebody(listener_pid(fd)),
        Err(Errno::CONNREFUSED | Errno::NOENT | Errno::NOTSOCK) => Listener::Nobody,
        Err(_) => Listener::Somebody(None),
    })
}

/// The pid of the process listening at the other end of the connected socket `fd`.
#[cfg(unix)]
fn listener_pid(fd: std::os::fd::OwnedFd) -> Option<u32> {
    let _runtime = tokio::runtime::Handle::try_current().ok()?;
    let stream = UnixStream::from_std(std::os::unix::net::UnixStream::from(fd)).ok()?;
    let pid = stream.peer_cred().ok()?.pid()?;
    u32::try_from(pid).ok().filter(|p| *p != 0)
}

#[cfg(all(test, unix))]
mod listener_tests {
    use super::*;

    /// A listener that accepts nothing fills its queue; the look still answers at once, and says somebody is
    /// there.
    #[tokio::test]
    async fn a_look_never_waits_on_a_listener_that_accepts_nothing() {
        let dir = std::env::temp_dir().join(format!("dzos-listener-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let path = dir.join("s.sock");
        assert_eq!(unix_listener(&path).ok(), Some(Listener::Nobody));
        // A queue of one: the standard library asks for the system's longest, which is more connections than
        // a process may hold open.
        let listening = rustix::net::socket(
            rustix::net::AddressFamily::UNIX,
            rustix::net::SocketType::STREAM,
            None,
        );
        let bound = listening.as_ref().is_ok_and(|fd| {
            rustix::net::SocketAddrUnix::new(&path).is_ok_and(|addr| {
                rustix::net::bind(fd, &addr).is_ok() && rustix::net::listen(fd, 1).is_ok()
            })
        });
        assert!(bound);
        // Connections nobody accepts, until the queue takes no more (none of these waits either).
        let mut held = Vec::new();
        let mut filled = false;
        for _ in 0..64 {
            let fd = rustix::net::socket(
                rustix::net::AddressFamily::UNIX,
                rustix::net::SocketType::STREAM,
                None,
            );
            let Ok(fd) = fd else { break };
            assert!(rustix::io::ioctl_fionbio(&fd, true).is_ok());
            let full = rustix::net::SocketAddrUnix::new(&path)
                .is_ok_and(|addr| rustix::net::connect(&fd, &addr).is_err());
            held.push(fd);
            if full {
                filled = true;
                break;
            }
        }
        assert!(filled, "the queue never filled");
        let looked = std::time::Instant::now();
        let found = unix_listener(&path).ok();
        assert!(looked.elapsed() < std::time::Duration::from_millis(500));
        // A full queue holds a connection waiting on Linux, which is somebody; macOS refuses it.
        if cfg!(target_os = "linux") {
            assert_eq!(found, Some(Listener::Somebody(None)));
        }
        drop(held);
        drop(listening);
        let again = std::os::unix::net::UnixListener::bind(dir.join("t.sock"));
        assert!(again.is_ok());
        assert_eq!(
            unix_listener(&dir.join("t.sock")).ok(),
            Some(Listener::Somebody(Some(std::process::id())))
        );
        drop(again);
        assert_eq!(
            unix_listener(&dir.join("t.sock")).ok(),
            Some(Listener::Nobody)
        );
        // A path no socket can have is an error of its own, never "somebody" and never "nobody".
        let long = dir.join("x".repeat(200)).join("s.sock");
        let said = unix_listener(&long).err().map(|e| e.to_string());
        assert!(
            said.as_deref()
                .is_some_and(|s| s.contains("cannot be a Unix socket's path")),
            "{said:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
