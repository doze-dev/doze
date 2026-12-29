//! Being asked to stop: SIGTERM or SIGINT on Unix, CTRL_BREAK or CTRL_C on Windows ([`crate::tree::Stop`] sends
//! these). The daemon waits on it to shut down gracefully; test helpers use it to play a well-behaved process.

use std::io;

/// Whether this process ignores the signal `number`. Asked before a handler is put in, it says what whoever started the
/// process wants: `nohup` and a script's `&` have it ignore a signal, and it is to go on ignoring it.
#[cfg(unix)]
#[allow(unsafe_code)] // one look at a signal's action: each block says why it is sound
#[must_use]
pub fn ignored(number: i32) -> bool {
    // SAFETY: sigaction is plain data; all zeroes is a valid value, filled in below.
    let mut now: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: with no new action this only reads the one there is; the pointer is to the local above.
    let asked = unsafe { libc::sigaction(number, std::ptr::null(), &raw mut now) };
    asked == 0 && now.sa_sigaction == libc::SIG_IGN
}

/// Waits until this process is asked to stop. The handlers are installed when this is first polled.
pub async fn stop_requested() -> io::Result<()> {
    install()?.requested().await
}

/// The stop handlers, installed now: from here on a stop request is caught and kept until [`Stop::requested`] sees
/// it, instead of ending the process. A daemon installs them before anyone can find it (its socket, its pid file), so
/// a stop that comes at once is still a graceful one.
pub fn install() -> io::Result<Stop> {
    imp::Handlers::install().map(Stop)
}

/// Stop handlers already installed ([`install`]).
pub struct Stop(imp::Handlers);

impl std::fmt::Debug for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stop")
    }
}

impl Stop {
    /// Waits until this process is asked to stop (or was asked since [`install`]).
    pub async fn requested(mut self) -> io::Result<()> {
        self.next().await
    }

    /// Waits for the next request to stop, the first one included (one asked since [`install`] counts): a daemon
    /// that is stopping waits again on the same handlers, so a second request that comes at any moment is seen.
    /// Requests that land together before this is polled count as one.
    pub async fn next(&mut self) -> io::Result<()> {
        self.0.wait().await;
        Ok(())
    }
}

#[cfg(unix)]
mod imp {
    use tokio::signal::unix::{Signal, SignalKind, signal};

    pub(crate) struct Handlers {
        term: Signal,
        int: Signal,
    }

    impl Handlers {
        pub(crate) fn install() -> std::io::Result<Handlers> {
            Ok(Handlers {
                term: signal(SignalKind::terminate())?,
                int: signal(SignalKind::interrupt())?,
            })
        }

        pub(crate) async fn wait(&mut self) {
            tokio::select! {
                _ = self.term.recv() => {},
                _ = self.int.recv() => {},
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use tokio::signal::windows::{CtrlBreak, CtrlC, ctrl_break, ctrl_c};

    pub(crate) struct Handlers {
        brk: CtrlBreak,
        c: CtrlC,
    }

    impl Handlers {
        pub(crate) fn install() -> std::io::Result<Handlers> {
            Ok(Handlers {
                brk: ctrl_break()?,
                c: ctrl_c()?,
            })
        }

        pub(crate) async fn wait(&mut self) {
            tokio::select! {
                _ = self.brk.recv() => {},
                _ = self.c.recv() => {},
            }
        }
    }
}
