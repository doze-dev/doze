//! A Unix socket's reading side that waits in `poll` before each read.
//!
//! macOS 27 now and then does not wake a blocking `read` on a Unix socket for a half-close that follows a write
//! (79 lost in 696,000; none in 3.27 million with `poll`: `spikes/e0-containers/eofwake/`). A client blocked in
//! such a read would wait for ever for an engine that has gone; waiting in `poll` sees it.

use std::io::{self, Read};
use std::os::unix::net::UnixStream;

use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// How long one `poll` waits before it is asked again. Not a timeout of the read: it only bounds a wait that
/// might have missed its wake-up.
const BOUND: Timespec = Timespec {
    tv_sec: 1,
    tv_nsec: 0,
};

/// See the module documentation.
#[derive(Debug)]
pub(crate) struct Polled(pub(crate) UnixStream);

impl Read for Polled {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut fds = [PollFd::new(&self.0, PollFlags::IN)];
            match poll(&mut fds, Some(&BOUND)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => continue,
                Ok(_) => {}
                Err(e) => return Err(e.into()),
            }
            match self.0.read(buf) {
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
