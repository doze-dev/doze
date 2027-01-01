//! The reading side of a connection to the engine: a read with an end of its own, when the caller must not wait for
//! ever, and with a question asked now and then while it has nothing. One with neither sleeps until the engine says
//! something or goes: a local socket's read needs no second look ([`LocalStream`]).

use crate::client::Client;
use crate::patience::Watch;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use doze_local::LocalStream;

/// See the module documentation.
#[derive(Debug)]
pub(crate) struct Polled {
    stream: LocalStream,
    /// How long one read waits for a byte before it fails; `None`: for as long as the peer is there.
    pub(crate) limit: Option<Duration>,
    /// When a read that has had nothing gives up; `None`: never.
    pub(crate) until: Option<Instant>,
    /// Asked now and then while a read has nothing.
    pub(crate) still: Option<Still>,
    /// How long the engine said nothing when a read gave up on it; `None` while none did.
    pub(crate) silent: Option<Duration>,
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
    /// Greets the engine at `socket`, on a connection of its own, and ends the wait when it greets nobody back.
    pub(crate) fn greeting(socket: PathBuf, watch: Watch) -> Still {
        let mut missed = 0;
        let ask = move || {
            let greets = Client::connect_within(&socket, "still there", "", watch.within);
            missed = greets.map_or(missed + 1, |_| 0);
            match missed < watch.times {
                true => Ok(()),
                false => Err("it does not answer any more".to_owned()),
            }
        };
        Still {
            every: watch.every,
            last: Instant::now(),
            ask: Box::new(ask),
        }
    }

    /// How long until it is asked in a read that has had nothing since `from`.
    fn due(&self, from: Instant) -> Duration {
        self.every.saturating_sub(self.last.max(from).elapsed())
    }

    fn asked(&mut self, from: Instant) -> io::Result<()> {
        if !self.due(from).is_zero() {
            return Ok(());
        }
        let said = (self.ask)();
        self.last = Instant::now();
        said.map_err(|why| io::Error::new(io::ErrorKind::TimedOut, why))
    }
}

impl Polled {
    pub(crate) fn new(stream: LocalStream, limit: Option<Duration>) -> Self {
        Self {
            stream,
            limit,
            until: None,
            still: None,
            silent: None,
        }
    }

    /// Whether the caller said when a wait is over.
    pub(crate) fn is_limited(&self) -> bool {
        self.limit.is_some() || self.until.is_some() || self.still.is_some()
    }

    /// Whether it has a limit and a question, for [`Self::be_again`].
    pub(crate) fn patience(&self) -> (Option<Duration>, bool) {
        (self.limit, self.still.is_some())
    }

    /// What one call had of its own goes again.
    pub(crate) fn be_again(&mut self, (limit, asks): (Option<Duration>, bool)) {
        self.limit = limit;
        if !asks {
            self.still = None;
        }
    }

    /// From now on a read waits for `limit`; `None`: for as long as the peer is there.
    pub(crate) fn limited(&mut self, limit: Option<Duration>) {
        self.limit = limit;
    }

    /// How long a read begun at `from` may sleep now, `None` for as long as nothing comes; an error once its limit or
    /// `until` has passed.
    fn sleeps(&self, from: Instant) -> io::Result<Option<Duration>> {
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
        let still = self.still.as_ref().map(|s| s.due(from));
        Ok([limit, until, still].into_iter().flatten().min())
    }
}

impl Polled {
    fn wait(&mut self, buf: &mut [u8], from: Instant) -> io::Result<usize> {
        loop {
            let sleeps = self.sleeps(from)?;
            match self.stream.read_within(buf, sleeps) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    self.still.as_mut().map_or(Ok(()), |s| s.asked(from))?;
                }
                done => return done,
            }
        }
    }
}

impl Read for Polled {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let from = Instant::now();
        let said = self.wait(buf, from);
        // The end that the caller set says nothing of the engine: a stream is left like that, too.
        let left = self.until.is_some_and(|until| until <= Instant::now());
        if !left
            && said
                .as_ref()
                .is_err_and(|e| e.kind() == io::ErrorKind::TimedOut)
        {
            self.silent = Some(Duration::from_secs(from.elapsed().as_secs().max(1)));
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A connection nobody says anything on wakes nobody: a read without a limit sleeps without one.
    #[test]
    fn only_what_the_caller_asked_for_wakes_a_read() {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut idle = Polled::new(ours.into(), None);
        assert_eq!(idle.sleeps(Instant::now()).unwrap(), None);
        idle.until = Some(Instant::now() + Duration::from_secs(60));
        let sleeps = idle.sleeps(Instant::now()).unwrap().unwrap();
        assert!(sleeps > Duration::from_secs(50), "{sleeps:?}");
    }

    #[test]
    fn a_silent_read_asks_now_and_then_and_ends_with_what_is_said_against_it() {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut silent = Polled::new(ours.into(), None);
        let asked = Arc::new(AtomicU32::new(0));
        let count = Arc::clone(&asked);
        silent.still = Some(Still {
            every: Duration::from_millis(20),
            last: Instant::now(),
            ask: Box::new(move || match count.fetch_add(1, Ordering::SeqCst) {
                0 | 1 => Ok(()),
                _ => Err("it is gone".to_owned()),
            }),
        });
        let from = Instant::now();
        let e = silent.read(&mut [0; 8]).unwrap_err();
        assert_eq!(e.to_string(), "it is gone");
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        assert!(from.elapsed() >= Duration::from_millis(60));
    }
}
