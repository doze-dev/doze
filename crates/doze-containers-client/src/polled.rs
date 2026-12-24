//! A Unix socket's reading side that waits in `poll` before each read.
//!
//! macOS 27 now and then does not wake a blocking `read` on a Unix socket for a half-close that follows a write
//! (79 lost in 696,000; none in 3.27 million with `poll`: `spikes/e0-containers/eofwake/`). A client blocked in
//! such a read would wait for ever for an engine that has gone; waiting in `poll` sees it.

use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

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
    /// How long one read waits for a byte before it fails; `None`: for as long as the peer is there.
    limit: Option<Duration>,
}

impl Polled {
    pub(crate) fn new(stream: UnixStream, limit: Option<Duration>) -> Self {
        Self { stream, limit }
    }
}

/// The shorter of [`BOUND`] and what is left of a read's limit.
fn wait_of(left: Option<Duration>) -> Timespec {
    let left = left.filter(|l| l.as_secs() < 1);
    left.map_or(BOUND, |l| Timespec {
        tv_sec: 0,
        tv_nsec: l.subsec_nanos().into(),
    })
}

impl Read for Polled {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let from = Instant::now();
        loop {
            let left = self.limit.map(|l| l.saturating_sub(from.elapsed()));
            if let (Some(limit), Some(Duration::ZERO)) = (self.limit, left) {
                let why = format!("it said nothing for {limit:?}");
                return Err(io::Error::new(io::ErrorKind::TimedOut, why));
            }
            let mut fds = [PollFd::new(&self.stream, PollFlags::IN)];
            match poll(&mut fds, Some(&wait_of(left))) {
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
