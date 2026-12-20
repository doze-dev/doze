#![allow(clippy::unwrap_used)]

use super::*;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;
use std::time::Instant;

/// A terminal stand-in: one end of a socket pair, each byte a key; it counts how often the reader looked.
struct Fake {
    end: UnixStream,
    looked: Arc<AtomicUsize>,
}

impl Source for Fake {
    fn fd(&self) -> BorrowedFd<'_> {
        self.end.as_fd()
    }

    fn take(&mut self, tx: &Sender<Msg>) -> Result<(), ()> {
        self.looked.fetch_add(1, Ordering::SeqCst);
        let mut buf = [0u8; 16];
        loop {
            match (&self.end).read(&mut buf) {
                Ok(0) => return Err(()),
                Ok(n) => {
                    for b in &buf[..n] {
                        tx.send(Msg::Key(Key::Char(char::from(*b))))
                            .map_err(|_| ())?;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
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
        },
        typist,
        looked,
    )
}

const SOON: Duration = Duration::from_secs(2);

#[test]
fn keys_arrive_and_a_stop_ends_the_reader_at_once() {
    let (source, mut typist, _) = fake();
    let (tx, rx) = mpsc::channel();
    let keys = Keys::start(source, tx).unwrap();
    typist.write_all(b"q").unwrap();
    assert_eq!(rx.recv_timeout(SOON).unwrap(), Msg::Key(Key::Char('q')));
    typist.write_all(b"jk").unwrap();
    assert_eq!(rx.recv_timeout(SOON).unwrap(), Msg::Key(Key::Char('j')));
    assert_eq!(rx.recv_timeout(SOON).unwrap(), Msg::Key(Key::Char('k')));
    // Asleep in `poll` with nothing to read: the stop's byte wakes it, with no period to wait out.
    std::thread::sleep(Duration::from_millis(100));
    let asked = Instant::now();
    keys.stop();
    assert!(
        asked.elapsed() < Duration::from_millis(200),
        "stop took {:?}",
        asked.elapsed()
    );
    // Its sender went with it.
    assert!(rx.recv_timeout(SOON).is_err());
}

#[test]
fn a_still_reader_sleeps_until_a_key_or_a_resize() {
    let (source, mut typist, looked) = fake();
    let (tx, rx) = mpsc::channel();
    let keys = Keys::start(source, tx).unwrap();
    // It looks once as it starts, then sleeps: the old reader looked four times a second.
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(looked.load(Ordering::SeqCst), 1);
    typist.write_all(b"x").unwrap();
    assert_eq!(rx.recv_timeout(SOON).unwrap(), Msg::Key(Key::Char('x')));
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

#[test]
fn a_terminal_that_has_gone_ends_the_reader() {
    let (source, typist, _) = fake();
    let (tx, rx) = mpsc::channel();
    let keys = Keys::start(source, tx).unwrap();
    drop(typist);
    let deadline = Instant::now() + SOON;
    while !keys.thread.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(keys.thread.is_finished());
    assert!(rx.recv_timeout(Duration::from_millis(10)).is_err());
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
