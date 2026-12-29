//! The terminal in the view's mode, and giving it back as it was however the view ends: left with a key, told to go
//! by a signal (`SIGTERM`, `SIGHUP`, a `SIGINT` from outside), or by a panic of any of its threads. A program that is
//! killed outright (`SIGKILL`) cannot give anything back.
//!
//! A terminal that goes away ends the program too, signal or not: a window that is closed, a connection that is cut,
//! a program under `nohup`. Nothing else may be relied on to notice, for crossterm reads a terminal that is gone for
//! ever, on a whole processor. And whatever holds a thread or a lock then, the program is over within [`LAST`].

use super::keys::{Source as _, Tty};
use super::modes;
use ratatui_crossterm::crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use ratatui_crossterm::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui_crossterm::crossterm::{cursor, execute};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::termios::{QueueSelector, tcdrain, tcflush};
use signal_hook::consts::{SIGCONT, SIGHUP, SIGINT, SIGKILL, SIGTERM};
use signal_hook::low_level;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Once, TryLockError};
use std::time::{Duration, Instant};

/// The terminal is as it was found.
const FREE: u8 = 0;
/// The view draws on it: raw, on the alternate screen, no cursor.
const DRAWN: u8 = 1;
/// A shell has it: raw, on the person's own screen.
const LENT: u8 = 2;

/// How the terminal stands. One for the program, which has one terminal.
static STANDS: AtomicU8 = AtomicU8::new(FREE);
/// Held while the view writes to the terminal, so that nothing is drawn after it was given back.
static WRITING: Mutex<()> = Mutex::new(());
/// How long a signal or a panic waits for a write to end. A terminal that takes nothing in must not hold it for ever.
const PATIENCE: Duration = Duration::from_millis(500);

/// How long an end from outside may take. After it the program is ended with nothing waited for.
const LAST: Duration = Duration::from_millis(1200);

/// What the terminal does not take in is being dropped, and the thread that does so ends the program.
static DROPS: AtomicBool = AtomicBool::new(false);
/// How long what is still being written then is dropped.
const REST: Duration = Duration::from_millis(200);

/// Whether the program was stopped (Ctrl-Z from outside, `kill -STOP`) and goes on: whoever had the terminal meanwhile
/// has set it to its own ways.
static WENT_ON: LazyLock<Arc<AtomicBool>> = LazyLock::new(Arc::default);

/// What a program that is cut off in a shell may have left on: colours, the mouse, the arrow and number keys' other codes.
const PLAIN: &[u8] = b"\x1b[0m\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1l\x1b>";

/// The view's hold on the terminal; dropping it gives the terminal back.
pub(super) struct Screen(());

impl Screen {
    /// Takes the terminal for the view.
    pub(super) fn enter() -> io::Result<Screen> {
        watch()?;
        enable_raw_mode()?;
        let screen = Screen(());
        let _writing = writing();
        STANDS.store(DRAWN, Ordering::SeqCst);
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            cursor::Hide
        )?;
        Ok(screen)
    }

    /// Lends the terminal to `shell`, which has it raw and off the view's screen, and takes it back.
    pub(super) fn lend<T>(&self, shell: impl FnOnce() -> T) -> T {
        {
            let _writing = writing();
            STANDS.store(LENT, Ordering::SeqCst);
            let _ = leave_view(&mut io::stdout());
        }
        let done = shell();
        let _writing = writing();
        STANDS.store(DRAWN, Ordering::SeqCst);
        let _ = io::stdout().write_all(PLAIN);
        let _ = take_view(&mut io::stdout());
        modes::forget();
        done
    }
}

/// Takes the terminal again after the program was stopped and goes on. What was typed meanwhile was not for the view.
pub(super) fn again() {
    WENT_ON.store(false, Ordering::SeqCst);
    // Once more from the start: raw is only set when it is not thought to be on.
    let _ = disable_raw_mode();
    let _ = enable_raw_mode();
    let _ = tcflush(io::stdin(), QueueSelector::IFlush);
    if STANDS.load(Ordering::SeqCst) != DRAWN {
        return;
    }
    let _writing = writing();
    let _ = take_view(&mut io::stdout());
}

impl Drop for Screen {
    fn drop(&mut self) {
        give_back();
    }
}

/// Held around everything the view writes to the terminal.
pub(super) fn writing() -> MutexGuard<'static, ()> {
    WRITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The same, waited for no longer than [`PATIENCE`].
fn writing_soon() -> Option<MutexGuard<'static, ()>> {
    let until = Instant::now() + PATIENCE;
    loop {
        match WRITING.try_lock() {
            Ok(held) => return Some(held),
            Err(TryLockError::Poisoned(held)) => return Some(held.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

fn take_view(out: &mut impl Write) -> io::Result<()> {
    execute!(
        out,
        EnterAlternateScreen,
        EnableBracketedPaste,
        Clear(ClearType::All),
        cursor::Hide
    )
}

fn leave_view(out: &mut impl Write) -> io::Result<()> {
    execute!(
        out,
        DisableBracketedPaste,
        cursor::Show,
        LeaveAlternateScreen
    )
}

/// Writes `bytes` to the terminal past the standard library's lock on it, which the command that opened the view
/// holds for as long as it runs: from another thread `stdout()` would wait for ever. A terminal that takes nothing
/// in (gone, or held with Ctrl-S) is given up after [`PATIENCE`].
fn write_past(mut bytes: &[u8]) {
    let out = io::stdout();
    let bound = Timespec::try_from(PATIENCE).ok();
    while !bytes.is_empty() {
        let mut fds = [PollFd::new(&out, PollFlags::OUT)];
        if !matches!(poll(&mut fds, bound.as_ref()), Ok(n) if n > 0) {
            return;
        }
        match rustix::io::write(&out, bytes) {
            Ok(n) if n > 0 => bytes = bytes.get(n..).unwrap_or_default(),
            _ => return,
        }
    }
}

/// Gives the terminal back as it was found; once, whoever comes first. What it is held with is given back, for a
/// caller that ends the program: until then nothing more is drawn.
fn give_back() -> Option<MutexGuard<'static, ()>> {
    let held = writing_soon();
    let mut said = Vec::new();
    match STANDS.swap(FREE, Ordering::SeqCst) {
        DRAWN => drop(leave_view(&mut said)),
        // It is on the person's own screen already; what follows starts a line of its own.
        // Unless a program in the shell has it on another one.
        LENT => {
            said.extend_from_slice(PLAIN);
            if modes::elsewhere() {
                let _ = execute!(said, LeaveAlternateScreen);
            }
            let _ = execute!(said, DisableBracketedPaste, cursor::Show);
            said.extend_from_slice(b"\r\n");
        }
        _ => return held,
    }
    write_past(&said);
    let _ = disable_raw_mode();
    held
}

/// Sees to it, once for the program, that a signal and a panic give the terminal back. While the view does not have
/// it, a panic is said and a signal ends the program as they always did.
fn watch() -> io::Result<()> {
    static PANICS: Once = Once::new();
    static SIGNALS: Mutex<bool> = Mutex::new(false);
    PANICS.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // First the terminal: the message is then read on the person's own screen.
            drop(give_back());
            before(info);
        }));
    });
    let mut watched = SIGNALS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !*watched {
        signal_hook::flag::register(SIGCONT, Arc::clone(&WENT_ON))?;
        end_from_outside()?;
        *watched = true;
    }
    Ok(())
}

/// What a sleep until the end of the program was ended by.
#[derive(Clone, Copy)]
enum End {
    /// One of the signals that end a program.
    Signal,
    /// The terminal is gone.
    Gone,
}

/// Sleeps until a signal wrote to `told` or `terminal` is gone.
fn until_the_end(told: &UnixStream, terminal: &Tty) -> End {
    let mut watched = true;
    loop {
        let fd = terminal.fd();
        let mut fds = vec![PollFd::new(told, PollFlags::IN)];
        if watched {
            // Asked for by name: macOS says a hang-up only to one who does.
            fds.push(PollFd::new(&fd, PollFlags::HUP));
        }
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return End::Signal,
        }
        let of = |at: usize| fds.get(at).map_or(PollFlags::empty(), PollFd::revents);
        if !of(0).is_empty() {
            return End::Signal;
        }
        if of(1).intersects(PollFlags::HUP | PollFlags::ERR) {
            return End::Gone;
        }
        // Not a descriptor that can be watched: the signals still are.
        watched &= of(1).is_empty();
    }
}

/// Ends the program as `signal` does, so that whoever started it sees how it ended.
fn end(signal: i32) -> ! {
    let _ = low_level::emulate_default_handler(signal);
    // The signal ends the program; should it not, the program still does.
    let _ = low_level::raise(SIGKILL);
    std::process::abort()
}

/// Drops what the terminal has not taken in, until nothing is written any more. A write that waited for room goes on as
/// soon as there is some, and would fill it once more behind a single drop. What keeps further writes off is given back.
fn drop_output() -> Option<MutexGuard<'static, ()>> {
    let until = Instant::now() + REST;
    let held = loop {
        let _ = tcflush(io::stdout(), QueueSelector::OFlush);
        match WRITING.try_lock() {
            Ok(held) => break Some(held),
            Err(TryLockError::Poisoned(held)) => break Some(held.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => break None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
        }
    };
    let _ = tcflush(io::stdout(), QueueSelector::OFlush);
    held
}

/// Ends the program as the hang-up does when `e` came of a terminal that is gone: whoever opened the view would say the
/// error on that terminal, and fail at that too. Not every such error says so: its size may be what was asked for.
pub(super) fn end_if_gone(e: &io::Error) {
    use rustix::io::Errno;
    let of = e.raw_os_error();
    let says_so = [Errno::IO, Errno::NXIO, Errno::PIPE]
        .iter()
        .any(|g| Some(g.raw_os_error()) == of);
    if says_so || is_gone() {
        end(SIGHUP);
    }
}

/// Whether the terminal's other end is closed.
pub(super) fn is_gone() -> bool {
    let stdin = io::stdin();
    let mut fds = [PollFd::new(&stdin, PollFlags::HUP)];
    let at_once = Timespec::default();
    let asked = poll(&mut fds, Some(&at_once)).is_ok();
    let [now] = fds.map(|f| f.revents());
    asked && now.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
}

/// Whether what the terminal does not take in is being dropped, for the program to end: nothing more is written then.
pub(super) fn drops() -> bool {
    DROPS.load(Ordering::SeqCst)
}

/// Whether the program was stopped and goes on, and the terminal was not taken again since.
pub(super) fn goes_on() -> bool {
    WENT_ON.load(Ordering::SeqCst)
}

/// A thread that sleeps until the program is ended from outside: it gives the terminal back and ends the program.
fn end_from_outside() -> io::Result<()> {
    let terminal = Tty::open()?;
    let (tell, told) = UnixStream::pair()?;
    tell.set_nonblocking(true)?;
    let which = Arc::new(AtomicUsize::new(0));
    for signal in [SIGTERM, SIGHUP, SIGINT] {
        // In this order: the byte that wakes the thread is written once the number is there.
        let number = usize::try_from(signal).unwrap_or(0);
        signal_hook::flag::register_usize(signal, Arc::clone(&which), number)?;
        low_level::pipe::register(signal, tell.try_clone()?)?;
    }
    std::thread::spawn(move || {
        let by = until_the_end(&told, &terminal);
        let signal = match (by, i32::try_from(which.load(Ordering::SeqCst))) {
            (End::Signal, Ok(signal @ 1..)) => signal,
            // As the signal that comes with it, when one does.
            _ => SIGHUP,
        };
        let _ = std::thread::Builder::new().spawn(move || {
            std::thread::sleep(LAST);
            DROPS.store(true, Ordering::SeqCst);
            let _held = drop_output();
            end(signal);
        });
        // There is nothing to give a terminal back to that is gone.
        let _held = matches!(by, End::Signal).then(give_back);
        // What was written is taken in first. macOS does not let a program go before that, however it ends, so that
        // a terminal which takes nothing in would keep it for good: the thread above drops what is left.
        let _ = tcdrain(io::stdout());
        // Taken in, or dropped for a write that goes on at once: that is not yet the end of it.
        while drops() {
            std::thread::park();
        }
        end(signal);
    });
    Ok(())
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
