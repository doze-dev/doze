//! A connection to the engine whose every wait ends soon after somebody asks for that: an engine that hangs says nothing
//! and hangs up on nobody, and a person's Ctrl-C has to be seen all the same. One that nobody ends has an end of its own.

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// How often a wait looks whether it is to end.
const STEP: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 200_000_000,
};
/// How long the engine may neither say nor take anything.
const SILENT_FOR: Duration = Duration::from_secs(300);

/// When a wait is to end, and what it then fails with.
#[derive(Clone, Copy)]
pub struct Ends<'a> {
    pub asked: &'a dyn Fn() -> bool,
    pub says: &'static str,
}

impl std::fmt::Debug for Ends<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.says)
    }
}

/// See the module documentation.
#[derive(Debug)]
pub struct Heard<'a> {
    stream: UnixStream,
    ends: Ends<'a>,
    silent_for: Duration,
}

impl<'a> Heard<'a> {
    pub(crate) fn new(stream: UnixStream, ends: Ends<'a>) -> io::Result<Heard<'a>> {
        stream.set_nonblocking(true)?;
        Ok(Heard {
            stream,
            ends,
            silent_for: SILENT_FOR,
        })
    }

    /// Does `what` once the engine is ready for it (`flags`).
    fn once(
        &self,
        flags: PollFlags,
        mut what: impl FnMut(&UnixStream) -> io::Result<usize>,
    ) -> io::Result<usize> {
        let from = Instant::now();
        loop {
            if (self.ends.asked)() {
                return Err(io::Error::other(self.ends.says));
            }
            if from.elapsed() > self.silent_for {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "the containers engine said nothing for {}s",
                        self.silent_for.as_secs()
                    ),
                ));
            }
            match poll(&mut [PollFd::new(&self.stream, flags)], Some(&STEP)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => continue,
                Ok(_) => {}
                Err(e) => return Err(e.into()),
            }
            match what(&self.stream) {
                // The engine is ready and the system is not: a moment, for `poll` would not wait. A write is not made again:
                // some of it may have gone.
                Err(e) if flags == PollFlags::IN && doze_local::short_of_memory(&e) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                done => return done,
            }
        }
    }
}

impl Read for Heard<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.once(PollFlags::IN, |mut s| s.read(buf))
    }
}

impl Write for Heard<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.once(PollFlags::OUT, |s| {
            doze_local::write_once(s, |s| s.write(buf))
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::Docker;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// An engine that takes a connection and does nothing: a read of its answer, and what is sent to it once its buffers
    /// are full, end when they are asked to.
    #[test]
    fn an_engine_that_hangs_holds_nobody() {
        let at = std::path::PathBuf::from("/tmp").join(format!("dz-heard-{}", std::process::id()));
        let _ = std::fs::remove_file(&at);
        let _hangs = UnixListener::bind(&at).unwrap();
        let docker = Docker::at(at.clone());
        let raised = AtomicBool::new(false);
        let asked = || raised.load(Ordering::SeqCst);
        let ends = Ends {
            asked: &asked,
            says: "stopped",
        };
        let within = |what: &dyn Fn() -> io::Error| {
            raised.store(false, Ordering::SeqCst);
            std::thread::scope(|s| {
                s.spawn(|| {
                    std::thread::sleep(Duration::from_millis(300));
                    raised.store(true, Ordering::SeqCst);
                });
                let from = Instant::now();
                assert_eq!(what().to_string(), "stopped");
                assert!(from.elapsed() < Duration::from_secs(5));
                assert!(from.elapsed() >= Duration::from_millis(250));
            });
        };
        within(&|| docker.get("/containers/x/archive", ends).unwrap_err());
        within(&|| {
            let sent = docker.send(("PUT", "/x"), "application/x-tar", &mut io::repeat(7), ends);
            sent.unwrap_err()
        });
        std::fs::remove_file(&at).unwrap();
    }

    #[test]
    fn a_read_the_system_has_no_memory_for_is_made_again_and_a_write_is_not() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let ends = Ends {
            asked: &|| false,
            says: "stopped",
        };
        let heard = Heard::new(ours, ends).unwrap();
        let mut refusals = 2;
        theirs.write_all(b"abc").unwrap();
        let mut call = |_: &UnixStream| {
            refusals -= 1;
            match refusals {
                0 => Ok(7),
                _ => Err(rustix::io::Errno::NOBUFS.into()),
            }
        };
        assert_eq!(heard.once(PollFlags::IN, &mut call).unwrap(), 7);
        let mut calls = 0;
        let sent = heard.once(PollFlags::OUT, |_| {
            calls += 1;
            Err(rustix::io::Errno::NOBUFS.into())
        });
        assert!(doze_local::short_of_memory(&sent.unwrap_err()));
        assert_eq!(calls, 1);
    }

    #[test]
    fn one_that_nobody_ends_has_an_end() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let ends = Ends {
            asked: &|| false,
            says: "stopped",
        };
        let mut heard = Heard::new(ours, ends).unwrap();
        heard.silent_for = Duration::from_millis(300);
        let end = heard.read(&mut [0; 8]).unwrap_err();
        assert_eq!(end.kind(), io::ErrorKind::TimedOut);
    }
}
