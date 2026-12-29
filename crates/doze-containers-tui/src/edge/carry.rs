//! Between the person's terminal and a shell in a container, both ways, until the shell ends. Nothing here waits for
//! the engine: an engine that has stopped answering must not keep the person in a shell that does not answer either.

use super::terminal::{self as ours, writing};
use super::{keys, modes};
use doze_containers_client::control::Op;
use doze_containers_client::{Client, LocalStream, StreamTicket};
use ratatui_crossterm::crossterm::terminal;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::io::{self, Read as _, Write as _};
use std::os::fd::AsFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How long one wait for a key or output lasts before the window's size is looked at again.
const BOUND: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 250_000_000,
};
/// How much of the first output is kept, to tell an engine's refusal from a shell.
const FIRST: usize = 512;
/// How long the engine may take to answer before it is said that it does not.
const SILENT: Duration = Duration::from_secs(2);
/// The most that is written to the shell at once: as much as there is always room for when there is any.
const PIECE: usize = 512;
/// The most typed or pasted that waits for a shell which does not read.
const TYPED: usize = 1 << 20;

/// How the shell was left.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Left {
    /// It ended, or the terminal did. The first of its output.
    Ended(Vec<u8>),
    /// The engine did not answer, and the person went back.
    Silent,
}

/// What the engine is asked beside the stream, on a thread of its own.
struct Beside {
    asks: Sender<Op>,
    asked: u64,
    answered: Arc<AtomicU64>,
    /// When it was asked what it has not answered yet.
    since: Instant,
}

impl Beside {
    fn start(client: Client) -> Beside {
        let (asks, asked) = channel();
        let answered = Arc::new(AtomicU64::new(0));
        let told = Arc::clone(&answered);
        std::thread::spawn(move || answer(client, &asked, &told));
        Beside {
            asks,
            asked: 0,
            answered,
            since: Instant::now(),
        }
    }

    fn waits(&self) -> bool {
        self.answered.load(Ordering::Acquire) < self.asked
    }

    fn ask(&mut self, op: Op) {
        if !self.waits() {
            self.since = Instant::now();
        }
        self.asked += 1;
        let _ = self.asks.send(op);
    }

    fn silent(&self) -> bool {
        self.waits() && self.since.elapsed() >= SILENT
    }
}

/// Asks `client` what comes, and counts what was answered, with a refusal too.
fn answer(mut client: Client, asked: &Receiver<Op>, answered: &AtomicU64) {
    for op in asked {
        let _ = client.call(op);
        if client.is_lost() {
            return;
        }
        answered.fetch_add(1, Ordering::AcqRel);
    }
}

/// What a wait was ended by.
struct Ready {
    keys: bool,
    output: bool,
    room: bool,
}

/// Waits a moment for a key, for output, and, with something `typed` still here, for the shell to take it.
fn ready(stream: &LocalStream, typed: bool) -> rustix::io::Result<Ready> {
    let stdin = io::stdin();
    let of_shell = match typed {
        true => PollFlags::IN | PollFlags::OUT,
        false => PollFlags::IN,
    };
    let mut fds = [
        PollFd::new(&stdin, PollFlags::IN),
        PollFd::new(stream, of_shell),
    ];
    match poll(&mut fds, Some(&BOUND)) {
        Ok(_) | Err(rustix::io::Errno::INTR) => {}
        Err(e) => return Err(e),
    }
    let [keys, shell] = fds.map(|f| f.revents());
    Ok(Ready {
        keys: !keys.is_empty(),
        output: shell.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR),
        room: shell.contains(PollFlags::OUT),
    })
}

/// How much is written at once, which a terminal that nobody reads takes in when what it holds is dropped.
const ROOM: usize = 1024;

/// Writes what a shell said, whole. `false`: the terminal takes nothing any more.
pub(super) fn show(bytes: &[u8]) -> bool {
    {
        let _writing = writing();
        modes::seen(bytes);
        let mut out = io::stdout();
        for piece in bytes.chunks(ROOM) {
            if ours::drops() {
                break;
            }
            if out.write_all(piece).and_then(|()| out.flush()).is_err() {
                return false;
            }
        }
    }
    // The program is being ended: a byte more, and it would wait for somebody to read it.
    while ours::drops() {
        std::thread::park();
    }
    true
}

/// Carries keys to the shell of `ticket` and its output to the terminal until either ends. `silent` says, once, that
/// the engine does not answer; Ctrl-C then goes back.
pub(super) fn carry(
    client: Client,
    ticket: &StreamTicket,
    stream: &LocalStream,
    silent: impl Fn(),
) -> Left {
    let mut beside = Beside::start(client);
    let (mut size, mut first, mut buf) = ((0, 0), Vec::new(), vec![0u8; 8192]);
    let (mut typed, mut said) = (Vec::new(), false);
    loop {
        if ours::goes_on() {
            ours::again();
        }
        // The shell's terminal is kept the size of this one.
        if let Ok(now) = terminal::window_size().map(|w| (w.columns, w.rows))
            && now != size
        {
            size = now;
            beside.ask(Op::StreamResize {
                stream: ticket.clone(),
                cols: now.0,
                rows: now.1,
            });
        }
        if beside.silent() && !said {
            silent();
        }
        said = beside.silent();
        let Ok(ready) = ready(stream, !typed.is_empty()) else {
            return Left::Ended(first);
        };
        if ready.output {
            let mut from = stream;
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => return Left::Ended(first),
                Ok(n) => n,
            };
            let bytes = buf.get(..n).unwrap_or_default();
            if first.len() < FIRST {
                first.extend_from_slice(bytes);
            }
            if !show(bytes) {
                return Left::Ended(first);
            }
        }
        if ready.keys {
            // Straight from the terminal: nothing may be held back in a buffer the wait cannot see.
            let n = match rustix::io::read(io::stdin().as_fd(), &mut *buf) {
                Ok(0) | Err(_) => return Left::Ended(first),
                Ok(n) => n,
            };
            let bytes = buf.get(..n).unwrap_or_default();
            if bytes.contains(&keys::INTERRUPT) {
                if said {
                    return Left::Silent;
                }
                // It is the shell's; and whether anything hears it is found out meanwhile.
                beside.ask(Op::EngineStatus);
            }
            if typed.len() < TYPED {
                typed.extend_from_slice(bytes);
            }
        }
        if ready.room {
            let piece = typed.get(..PIECE.min(typed.len())).unwrap_or_default();
            let mut to = stream;
            match to.write(piece) {
                Ok(n) => drop(typed.drain(..n)),
                Err(_) => return Left::Ended(first),
            }
        }
    }
}
