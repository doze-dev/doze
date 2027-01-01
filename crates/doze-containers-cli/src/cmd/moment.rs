//! What the system refuses only for a moment on this run's own streams, when whoever shares them made them so that they
//! never wait. It is asked again, and is never taken for the end. So is a read when macOS is short of memory for sockets (a
//! program that starts another often gives it sockets for streams); a write is not, for some of it may have gone.

use crate::refused::wrote_nothing;
use std::io::{self, ErrorKind};
use std::time::Duration;

/// How long until it is asked again, at first and at most.
const PAUSES: (Duration, Duration) = (Duration::from_millis(2), Duration::from_millis(50));

/// Whether `e`, of a read, says nothing of the stream itself.
fn read_nothing(e: &io::Error) -> bool {
    wrote_nothing(e) || doze_os::local::short_of_memory(e)
}

/// The next of `from`.
pub(super) fn read(from: &mut dyn io::Read, buf: &mut [u8]) -> io::Result<usize> {
    again(|| from.read(buf), read_nothing)
}

/// Does `what` again for as long as it is refused for the moment and did nothing, which `passes` says.
fn again<T>(
    mut what: impl FnMut() -> io::Result<T>,
    passes: fn(&io::Error) -> bool,
) -> io::Result<T> {
    let (mut pause, most) = PAUSES;
    loop {
        match what() {
            Err(e) if passes(&e) => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(most);
            }
            done => return done,
        }
    }
}

/// All of `bytes` written on `to`, and out of its buffer.
pub(super) fn write_all(to: &mut dyn io::Write, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        // Not the writer's own `write_all`: it does not say how much it had written when it was refused.
        match again(|| to.write(bytes), wrote_nothing)? {
            0 => return Err(ErrorKind::WriteZero.into()),
            n => bytes = bytes.get(n..).unwrap_or_default(),
        }
    }
    again(|| to.flush(), wrote_nothing)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::io::{Read, Write};

    fn no_memory() -> io::Error {
        io::Error::from_raw_os_error(if cfg!(target_os = "macos") { 55 } else { 105 })
    }

    /// A stream that refuses with the next of these first, and takes or gives three bytes at a time.
    struct Refuses(Vec<io::Error>, Vec<u8>);

    impl Refuses {
        fn turn(&mut self) -> io::Result<()> {
            self.0.pop().map_or(Ok(()), Err)
        }
    }

    impl Write for Refuses {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let some = bytes.get(..3).unwrap_or(bytes);
            // macOS says it of a write of which some went.
            if self.0.last().is_some_and(doze_os::local::short_of_memory) {
                self.1.extend_from_slice(some);
            }
            self.turn()?;
            self.1.extend_from_slice(some);
            Ok(some.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for Refuses {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.turn()?;
            self.1.as_slice().read(buf)
        }
    }

    fn waits() -> Vec<io::Error> {
        vec![ErrorKind::WouldBlock.into(), ErrorKind::Interrupted.into()]
    }

    #[test]
    fn nothing_is_lost_of_what_is_refused_for_a_moment() {
        let mut to = Refuses(waits(), Vec::new());
        write_all(&mut to, b"one, two, three").unwrap();
        assert_eq!(to.1, b"one, two, three");
        let mut from = Refuses(waits(), b"abc".to_vec());
        from.0.push(no_memory());
        assert_eq!(read(&mut from, &mut [0; 8]).unwrap(), 3);
    }

    #[test]
    fn a_write_of_which_some_may_have_gone_is_not_made_again() {
        let mut to = Refuses(vec![no_memory()], Vec::new());
        let why = write_all(&mut to, b"one, two").unwrap_err();
        assert!(doze_os::local::short_of_memory(&why));
        assert_eq!(to.1, b"one");
    }
}
