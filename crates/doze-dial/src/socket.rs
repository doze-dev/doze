//! The raced connection as ureq's transport. ureq's own `TcpTransport` is not exported, so this is the same thing in
//! a few lines: the socket, ureq's buffers, and each read and write bounded by the time ureq says is left.

use crate::race::{SHORT, short_of_memory};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use ureq::unversioned::transport::{Buffers, LazyBuffers, NextTimeout, ShutdownHandle, Transport};

/// An open TCP connection carrying one request (and more, when ureq pools it).
pub struct Socket {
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
    pub(crate) fn new(stream: TcpStream, buffers: LazyBuffers) -> Socket {
        Socket {
            stream: Arc::new(stream),
            buffers,
            read: None,
            write: None,
        }
    }

    /// The handle for `ConnectionDetails::register_shutdown` (ureq implements it for `TcpStream`).
    pub(crate) fn shutdown_handle(&self) -> Weak<dyn ShutdownHandle> {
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

/// Sends all of `out` on `stream` by `write`. What the system had no memory for is not sent again, since some of it may have
/// gone: nothing more goes on this connection then, and whoever asked asks again on another.
fn send(
    stream: &TcpStream,
    write: impl FnOnce(&mut &TcpStream) -> io::Result<()>,
) -> io::Result<()> {
    let mut to = stream;
    let sent = write(&mut to);
    if sent.as_ref().is_err_and(short_of_memory) {
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
    sent
}

/// The longest wait between two tries of a read.
const LONGEST: Duration = Duration::from_millis(100);

impl Socket {
    /// Reads once by `read`, and again after what is not the end of a read, with what is left of the time `want`.
    fn receive(
        &mut self,
        want: Option<Duration>,
        timeout: NextTimeout,
        mut read: impl FnMut(&mut &TcpStream, &mut [u8]) -> io::Result<usize>,
    ) -> Result<usize, ureq::Error> {
        let started = Instant::now();
        let into = self.buffers.input_append_buf();
        let mut wait = SHORT;
        loop {
            match read(&mut &*self.stream, into) {
                // The system has no memory for it: a moment, longer each time, and once more.
                Err(e) if short_of_memory(&e) => {
                    let left = want.map(|total| total.saturating_sub(started.elapsed()));
                    std::thread::sleep(left.map_or(wait, |left| left.min(wait)));
                    wait = (wait * 2).min(LONGEST);
                }
                // A signal (EINTR) is not the end of the read (Linux does not restart a socket read with a timeout
                // set): read again with what is left of the time, as ureq's own read does. Without a timeout the
                // signal is the caller's own interruption, and is said as it is.
                Err(e) if e.kind() == io::ErrorKind::Interrupted && want.is_some() => {}
                r => return r.map_err(|e| said(e, timeout)),
            }
            let Some(total) = want else {
                continue;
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
        send(&self.stream, |to| to.write_all(out)).map_err(|e| said(e, timeout))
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
        let n = self.receive(want, timeout, |from, into| from.read(into))?;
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use ureq::Timeout;
    use ureq::unversioned::transport::time;

    fn no_memory() -> io::Error {
        io::Error::from_raw_os_error(if cfg!(target_os = "macos") { 55 } else { 105 })
    }

    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let ours = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        (ours, l.accept().unwrap().0)
    }

    fn within(limit: Duration) -> NextTimeout {
        NextTimeout {
            after: time::Duration::Exact(limit),
            reason: Timeout::RecvBody,
            ..NextTimeout::default()
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_read_the_system_has_no_memory_for_is_made_again_in_its_time() {
        let (ours, mut theirs) = pair();
        theirs.write_all(b"abc").unwrap();
        let mut s = Socket::new(ours, LazyBuffers::new(64, 64));
        let (mut refusals, limit) = (2, Duration::from_secs(5));
        let read = s.receive(Some(limit), within(limit), |from, into| {
            if refusals > 0 {
                refusals -= 1;
                return Err(no_memory());
            }
            from.read(into)
        });
        assert_eq!(read.unwrap(), 3);
        let (limit, mut tries) = (Duration::from_secs(1), 0);
        let late = s.receive(Some(limit), within(limit), |_, _| {
            tries += 1;
            Err(no_memory())
        });
        // 5, 10, 20, 40, 80 and then 100 ms apart.
        assert!(tries <= 15, "{tries}");
        assert!(matches!(late, Err(ureq::Error::Timeout(_))), "{late:?}");
    }

    #[cfg(unix)]
    #[test]
    fn after_a_write_the_system_had_no_memory_for_nothing_more_is_sent() {
        let (ours, mut theirs) = pair();
        let refused = send(&ours, |to| {
            to.write_all(b"ab")?;
            Err(no_memory())
        });
        assert!(short_of_memory(&refused.unwrap_err()));
        assert!((&ours).write_all(b"abcd").is_err());
        let mut came = Vec::new();
        theirs.read_to_end(&mut came).unwrap();
        assert_eq!(came, b"ab");
    }
}
