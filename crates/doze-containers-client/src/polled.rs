//! A Unix socket's reading side that waits in `poll` before each read.
//!
//! macOS 27 now and then does not wake a blocking `read` on a Unix socket for a half-close that follows a write
//! (79 lost in 696,000; none in 3.27 million with `poll`: `spikes/e0-containers/eofwake/`). A client blocked in
//! such a read would wait for ever for an engine that has gone; waiting in `poll` sees it.

use std::io::{self, Read};
use std::os::unix::net::UnixStream;

use std::time::Instant;

use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// How long one `poll` waits before it is asked again. Not a timeout of the read: it only bounds a wait that
/// might have missed its wake-up.
const BOUND: Timespec = Timespec {
    tv_sec: 1,
    tv_nsec: 0,
};

/// See the module documentation.
#[derive(Debug)]
pub(crate) struct Polled {
    stream: UnixStream,
    /// When a read that has had nothing gives up; `None`: never.
    pub(crate) until: Option<Instant>,
}

impl Polled {
    pub(crate) fn new(stream: UnixStream) -> Polled {
        Polled {
            stream,
            until: None,
        }
    }

    /// How long the next `poll` waits; an error once `until` has passed.
    fn wait(&self) -> io::Result<Timespec> {
        let Some(until) = self.until else {
            return Ok(BOUND);
        };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time"));
        }
        Ok(match i64::try_from(left.as_secs()) {
            Ok(0) => Timespec {
                tv_sec: 0,
                tv_nsec: left.subsec_nanos().into(),
            },
            _ => BOUND,
        })
    }
}

impl Read for Polled {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let bound = self.wait()?;
            let mut fds = [PollFd::new(&self.stream, PollFlags::IN)];
            match poll(&mut fds, Some(&bound)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => continue,
                Ok(_) => {}
                Err(e) => return Err(e.into()),
            }
            match self.stream.read(buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                other => return other,
            }
        }
    }
}
