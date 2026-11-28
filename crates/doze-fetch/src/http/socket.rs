//! The raced connection as ureq's transport. ureq's own `TcpTransport` is not exported, so this is the same thing in
//! a few lines: the socket, ureq's buffers, and each read and write bounded by the time ureq says is left.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use ureq::unversioned::transport::{Buffers, LazyBuffers, NextTimeout, ShutdownHandle, Transport};

/// An open TCP connection carrying one request (and more, when ureq pools it).
pub(super) struct Socket {
    /// Shared (weakly) with the agent, so `Agent::shutdown` can interrupt I/O blocked on it, as ureq's own does.
    stream: Arc<TcpStream>,
    buffers: LazyBuffers,
    // The timeouts last set on the socket, so an unchanged one costs no system call.
    read: Option<Duration>,
    write: Option<Duration>,
}

/// ureq's `Transport` must be `Debug`; a derived one (the peer address, the buffers) cost 1 KB never printed.
impl std::fmt::Debug for Socket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Socket")
    }
}

impl Socket {
    pub(super) fn new(stream: TcpStream, buffers: LazyBuffers) -> Socket {
        Socket {
            stream: Arc::new(stream),
            buffers,
            read: None,
            write: None,
        }
    }

    /// The handle for `ConnectionDetails::register_shutdown` (ureq implements it for `TcpStream`).
    pub(super) fn shutdown_handle(&self) -> Weak<dyn ShutdownHandle> {
        Arc::downgrade(&self.stream) as Weak<dyn ShutdownHandle>
    }
}

/// The time an I/O step may take, or the timeout's error when none is left.
fn left(timeout: NextTimeout) -> Result<Option<Duration>, ureq::Error> {
    if timeout.after.is_not_happening() {
        return Ok(None);
    }
    if timeout.after.is_zero() {
        return Err(ureq::Error::Timeout(timeout.reason));
    }
    Ok(Some(*timeout.after))
}

/// Sets a socket timeout when it changed. macOS refuses a change once the peer has closed with data unread; the
/// answer may still be readable, so the read itself is left to say how it ended (as ureq does).
fn set(
    stream: &TcpStream,
    last: &mut Option<Duration>,
    want: Option<Duration>,
    how: fn(&TcpStream, Option<Duration>) -> io::Result<()>,
) -> io::Result<()> {
    if *last == want {
        return Ok(());
    }
    match how(stream, want) {
        Ok(()) => *last = want,
        Err(e) if cfg!(target_os = "macos") && e.kind() == io::ErrorKind::InvalidInput => {}
        Err(e) => return Err(e),
    }
    Ok(())
}

/// An I/O error as ureq's: a socket timeout is the timeout that applied.
fn said(e: io::Error, timeout: NextTimeout) -> ureq::Error {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ureq::Error::Timeout(timeout.reason),
        _ => ureq::Error::Io(e),
    }
}

impl Transport for Socket {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        let timeout = timeout.for_write();
        let want = left(timeout)?;
        set(
            &self.stream,
            &mut self.write,
            want,
            TcpStream::set_write_timeout,
        )?;
        // ureq never asks for more than it wrote to the buffer; if it did, sending a short request would be worse
        // than saying so.
        let Some(out) = self.buffers.output().get(..amount) else {
            return Err(ureq::Error::Io(io::Error::other(format!(
                "asked to send {amount} bytes from a smaller buffer"
            ))));
        };
        (&*self.stream).write_all(out).map_err(|e| said(e, timeout))
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let timeout = timeout.for_read();
        let want = left(timeout)?;
        set(
            &self.stream,
            &mut self.read,
            want,
            TcpStream::set_read_timeout,
        )?;
        let started = Instant::now();
        let into = self.buffers.input_append_buf();
        let n = loop {
            match (&*self.stream).read(into) {
                // A signal (EINTR) is not the end of the read (Linux does not restart a socket read with a timeout
                // set): read again with what is left of the time, as ureq's own read does. Without a timeout the
                // signal is the caller's own interruption, and is said as it is.
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                    let Some(total) = want else {
                        return Err(ureq::Error::Io(e));
                    };
                    let rest = total.saturating_sub(started.elapsed());
                    if rest.is_zero() {
                        return Err(ureq::Error::Timeout(timeout.reason));
                    }
                    set(
                        &self.stream,
                        &mut self.read,
                        Some(rest),
                        TcpStream::set_read_timeout,
                    )?;
                }
                r => break r.map_err(|e| said(e, timeout))?,
            }
        };
        self.buffers.input_appended(n);
        Ok(n > 0)
    }

    fn is_open(&mut self) -> bool {
        // Open when nothing is waiting to be read and the peer has not closed: a pooled connection the server
        // dropped, or one with stray bytes on it, is not reused.
        if self.stream.set_nonblocking(true).is_err() {
            return false;
        }
        let mut one = [0u8];
        let open = matches!((&*self.stream).read(&mut one), Err(e) if e.kind() == io::ErrorKind::WouldBlock);
        self.stream.set_nonblocking(false).is_ok() && open
    }
}
