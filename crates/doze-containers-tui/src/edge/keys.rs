//! The key reader: a thread that sleeps in `poll` on the terminal and on a wake socket, so a still screen wakes it
//! for nothing. It wakes for a key (the terminal has bytes), for a change of window size (`SIGWINCH`, written to the
//! wake socket) and for its stop (a byte written there by [`Keys::stop`]). What woke it is read through crossterm,
//! which parses the bytes and keeps the window's size: the reader only decides when to ask it.

use super::inbox::Outbox;
use super::terminal::goes_on;
use crate::msg::{Key, Msg};
use ratatui_crossterm::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use rustix::event::{PollFd, PollFlags, poll};
use signal_hook::consts::{SIGCONT, SIGWINCH};
use signal_hook::low_level::{pipe, unregister};
use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// Where keys come from: a descriptor that turns readable when there is something, and a way to take what there is.
pub(super) trait Source: Send + 'static {
    /// What `poll` waits on.
    fn fd(&self) -> BorrowedFd<'_>;
    /// Sends every message that has arrived, without waiting; whether there was anything. `Err` when the source has
    /// gone or the loop has.
    fn take(&mut self, tx: &Outbox) -> Result<bool, ()>;
}

/// The terminal the view runs in, read by crossterm: standard input when it is the terminal, else `/dev/tty` (as
/// crossterm itself chooses; a descriptor of our own on the same terminal turns readable when it does).
pub(super) enum Tty {
    Stdin(io::Stdin),
    Opened(std::fs::File),
}

impl Tty {
    pub(super) fn open() -> io::Result<Self> {
        if io::stdin().is_terminal() {
            Ok(Self::Stdin(io::stdin()))
        } else {
            Ok(Self::Opened(std::fs::File::open("/dev/tty")?))
        }
    }
}

impl Source for Tty {
    fn fd(&self) -> BorrowedFd<'_> {
        match self {
            Self::Stdin(s) => s.as_fd(),
            Self::Opened(f) => f.as_fd(),
        }
    }

    fn take(&mut self, tx: &Outbox) -> Result<bool, ()> {
        let mut some = false;
        // Everything crossterm holds or can read now; a resize it was told of arrives here too.
        while event::poll(Duration::ZERO).map_err(|_| ())? {
            let msg = match event::read().map_err(|_| ())? {
                Event::Key(k) if k.kind != KeyEventKind::Release => {
                    key_of(k.code, k.modifiers).map(Msg::Key)
                }
                Event::Paste(text) => Some(Msg::Pasted(text)),
                Event::Resize(..) => Some(Msg::Resize),
                _ => None,
            };
            if let Some(m) = msg {
                tx.send(m)?;
            }
            some = true;
        }
        Ok(some)
    }
}

/// Ctrl-C as the terminal gives it.
pub(super) const INTERRUPT: u8 = 3;

/// How long the reader waits before it asks once more for what it is not told.
const PAUSE: Duration = Duration::from_millis(50);

/// A running key reader; [`Keys::stop`] ends it.
pub(super) struct Keys {
    stop: Arc<AtomicBool>,
    wake: UnixStream,
    thread: JoinHandle<()>,
}

impl Keys {
    /// Starts reading `source` on a thread of its own, sending what arrives to `tx`.
    pub(super) fn start(source: impl Source, tx: Outbox) -> io::Result<Self> {
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        // A change of window size writes to the wake socket (signal-hook writes from the handler, without blocking),
        // and so does the program going on after it was stopped.
        let mut told = Vec::new();
        for signal in [SIGWINCH, SIGCONT] {
            told.push(pipe::register(signal, wake.try_clone()?)?);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            read(source, &woken, &stopped, &tx);
            for signal in told {
                unregister(signal);
            }
        });
        Ok(Self { stop, wake, thread })
    }

    /// Ends the reader and waits for its thread: it is woken at once, wherever it sleeps.
    pub(super) fn stop(self) {
        self.stop.store(true, Ordering::Release);
        // Full only if a byte is already there, and one is enough.
        let _ = (&self.wake).write(&[1]);
        let _ = self.thread.join();
    }
}

/// The reader's loop: take what has arrived, sleep until something might have, until stopped or gone.
fn read(mut source: impl Source, woken: &UnixStream, stop: &AtomicBool, tx: &Outbox) {
    // How often in a row there was something and it was not told: half of a key's bytes, or a parser that missed them.
    let (mut there, mut untold) = (false, 0);
    loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        match source.take(tx) {
            Ok(some) => untold = if there && !some { untold + 1 } else { 0 },
            Err(()) => return,
        }
        if untold > 3 {
            std::thread::sleep(PAUSE);
        }
        let (gone, woke) = {
            let fd = source.fd();
            let mut fds = [
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(woken, PollFlags::IN),
            ];
            match poll(&mut fds, None) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(_) => return,
            }
            let [tty, wake] = fds;
            there = tty.revents().contains(PollFlags::IN);
            (
                tty.revents()
                    .intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL),
                wake.revents().contains(PollFlags::IN),
            )
        };
        if woke {
            let mut sink = [0u8; 64];
            while matches!((&*woken).read(&mut sink), Ok(n) if n > 0) {}
            // The loop takes the terminal again; it draws as after a resize.
            if goes_on() && tx.send(Msg::Resize).is_err() {
                return;
            }
        }
        // A terminal that has gone is not read once more: crossterm would read its end for ever. `terminal` ends the
        // program then, also when it goes while crossterm reads.
        if gone {
            return;
        }
    }
}

fn key_of(code: KeyCode, mods: KeyModifiers) -> Option<Key> {
    Some(match code {
        KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => Key::Interrupt,
        KeyCode::Char('k') if mods.contains(KeyModifiers::CONTROL) => Key::Jump,
        // Any other key with Ctrl or Alt held is no key of this view: Ctrl-X is not `x`, and nor is it a letter
        // typed into the filter.
        _ if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => return None,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace | KeyCode::Delete => Key::Backspace,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        _ => return None,
    })
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
