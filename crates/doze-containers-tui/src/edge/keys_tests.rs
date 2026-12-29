#![allow(clippy::unwrap_used)]

use super::super::inbox::{Inbox, channel};
use super::*;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

/// A terminal stand-in: one end of a socket pair, each byte a key; it counts how often the reader looked.
struct Fake {
    end: UnixStream,
    looked: Arc<AtomicUsize>,
    /// Never says what there is, as a parser does that was told of it too early.
    deaf: bool,
}

impl Source for Fake {
    fn fd(&self) -> BorrowedFd<'_> {
        self.end.as_fd()
    }

    fn take(&mut self, tx: &Outbox) -> Result<bool, ()> {
        self.looked.fetch_add(1, Ordering::SeqCst);
        if self.deaf {
            return Ok(false);
        }
        let (mut buf, mut some) = ([0u8; 16], false);
        loop {
            match (&self.end).read(&mut buf) {
                Ok(0) => return Err(()),
                Ok(n) => {
                    for b in &buf[..n] {
                        tx.send(Msg::Key(Key::Char(char::from(*b))))?;
                    }
                    some = true;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(some),
                Err(_) => return Err(()),
            }
        }
    }
}

fn fake() -> (Fake, UnixStream, Arc<AtomicUsize>) {
    let (end, typist) = UnixStream::pair().unwrap();
    end.set_nonblocking(true).unwrap();
    let looked = Arc::new(AtomicUsize::new(0));
    (
        Fake {
            end,
            looked: Arc::clone(&looked),
            deaf: false,
        },
        typist,
        looked,
    )
}

const SOON: Duration = Duration::from_secs(2);

/// The next message that came, the ones after it left in `got`.
fn soon(got: &mut Vec<Msg>, rx: &Inbox) -> Msg {
    if got.is_empty() {
        *got = rx.wait(SOON, Instant::now());
    }
    got.remove(0)
}

#[test]
fn keys_arrive_and_a_stop_ends_the_reader_at_once() {
    let (source, mut typist, _) = fake();
    let ((tx, rx), mut got) = (channel(), Vec::new());
    let keys = Keys::start(source, tx).unwrap();
    typist.write_all(b"q").unwrap();
    assert_eq!(soon(&mut got, &rx), Msg::Key(Key::Char('q')));
    typist.write_all(b"jk").unwrap();
    assert_eq!(soon(&mut got, &rx), Msg::Key(Key::Char('j')));
    assert_eq!(soon(&mut got, &rx), Msg::Key(Key::Char('k')));
    // Asleep in `poll` with nothing to read: the stop's byte wakes it, with no period to wait out.
    std::thread::sleep(Duration::from_millis(100));
    let asked = Instant::now();
    keys.stop();
    assert!(
        asked.elapsed() < Duration::from_millis(200),
        "stop took {:?}",
        asked.elapsed()
    );
}

#[test]
fn a_still_reader_sleeps_until_a_key_or_a_resize() {
    let (source, mut typist, looked) = fake();
    let ((tx, rx), mut got) = (channel(), Vec::new());
    let keys = Keys::start(source, tx).unwrap();
    // It looks once as it starts, then sleeps: the old reader looked four times a second.
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(looked.load(Ordering::SeqCst), 1);
    typist.write_all(b"x").unwrap();
    assert_eq!(soon(&mut got, &rx), Msg::Key(Key::Char('x')));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(looked.load(Ordering::SeqCst), 2);
    // A change of window size wakes it to ask crossterm, which holds the resize.
    signal_hook::low_level::raise(signal_hook::consts::SIGWINCH).unwrap();
    let deadline = Instant::now() + SOON;
    while looked.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(looked.load(Ordering::SeqCst), 3);
    keys.stop();
}

/// What is there and never told is asked for now and then, not without a pause.
#[test]
fn a_key_that_is_never_told_does_not_spin_the_reader() {
    let (mut source, mut typist, looked) = fake();
    source.deaf = true;
    let (tx, _rx) = channel();
    let keys = Keys::start(source, tx).unwrap();
    typist.write_all(b"j").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(looked.load(Ordering::SeqCst) < 25);
    keys.stop();
}

#[test]
fn a_terminal_that_has_gone_ends_the_reader() {
    let (source, typist, _) = fake();
    let (tx, rx) = channel();
    let keys = Keys::start(source, tx).unwrap();
    drop(typist);
    let deadline = Instant::now() + SOON;
    while !keys.thread.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(keys.thread.is_finished());
    assert!(rx.now().is_empty());
    keys.stop();
}

#[test]
fn a_letter_with_ctrl_or_alt_is_not_the_letter() {
    // Ctrl-X must not stop a container, nor ⌥⌫ ask to remove one.
    for code in [KeyCode::Char('x'), KeyCode::Char('s'), KeyCode::Backspace] {
        assert_eq!(key_of(code, KeyModifiers::CONTROL), None, "{code:?}");
        assert_eq!(key_of(code, KeyModifiers::ALT), None, "{code:?}");
    }
    assert_eq!(
        key_of(KeyCode::Char('X'), KeyModifiers::SHIFT),
        Some(Key::Char('X'))
    );
    assert_eq!(
        key_of(KeyCode::Char('k'), KeyModifiers::CONTROL),
        Some(Key::Jump)
    );
}
