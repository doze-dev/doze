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
    /// When a read that has had nothing gives up; `None`: never.
    pub(crate) until: Option<Instant>,
    /// Asked now and then while a read has nothing.
    pub(crate) still: Option<Still>,
}

/// What a wait that may last goes on for: asked every so often, it says why no more.
pub(crate) struct Still {
    pub(crate) every: Duration,
    pub(crate) last: Instant,
    pub(crate) ask: Box<dyn FnMut() -> Result<(), String> + Send>,
}

impl std::fmt::Debug for Still {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Still(every {:?})", self.every)
    }
}

impl Still {
    fn asked(&mut self) -> io::Result<()> {
        if self.last.elapsed() < self.every {
            return Ok(());
        }
        let said = (self.ask)();
        self.last = Instant::now();
        said.map_err(|why| io::Error::new(io::ErrorKind::TimedOut, why))
    }
}

impl Polled {
    pub(crate) fn new(stream: UnixStream, limit: Option<Duration>) -> Self {
        Self {
            stream,
            limit,
            until: None,
            still: None,
        }
    }

    /// How long the next `poll` of a read begun at `from` waits; an error once its limit or `until` has passed.
    fn wait(&self, from: Instant) -> io::Result<Timespec> {
        let late = |why: String| Err(io::Error::new(io::ErrorKind::TimedOut, why));
        let limit = self.limit.map(|l| l.saturating_sub(from.elapsed()));
        if let (Some(limit), Some(Duration::ZERO)) = (self.limit, limit) {
            return late(format!("it said nothing for {limit:?}"));
        }
        let until = self.until;
        let until = until.map(|u| u.saturating_duration_since(Instant::now()));
        if until == Some(Duration::ZERO) {
            return late("no answer in time".into());
        }
        let left = limit.into_iter().chain(until).min();
        let left = left.filter(|l| l.as_secs() < 1);
        Ok(left.map_or(BOUND, |l| Timespec {
            tv_sec: 0,
            tv_nsec: l.subsec_nanos().into(),
        }))
    }
}

impl Read for Polled {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let from = Instant::now();
        loop {
            let bound = self.wait(from)?;
            let mut fds = [PollFd::new(&self.stream, PollFlags::IN)];
            match poll(&mut fds, Some(&bound)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => {
                    self.still.as_mut().map_or(Ok(()), Still::asked)?;
                    continue;
                }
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
