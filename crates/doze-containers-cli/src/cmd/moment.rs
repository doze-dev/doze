//! What the system refuses only for a moment: a read or a write on this run's own streams when macOS is short of memory for
//! sockets (a program that starts another often gives it sockets for streams), or when whoever shares them made them so
//! that they never wait. It is asked again, and is never taken for the end.

use std::io::{self, ErrorKind};
use std::time::Duration;

/// How long until it is asked again, at first and at most.
const PAUSES: (Duration, Duration) = (Duration::from_millis(2), Duration::from_millis(50));

/// Whether `e` says nothing of the stream itself.
fn passes(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
        || doze_os::local::short_of_memory(e)
}

/// Does `what`, which did nothing when it failed, again for as long as it is refused for the moment.
pub(super) fn again<T>(mut what: impl FnMut() -> io::Result<T>) -> io::Result<T> {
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
        match again(|| to.write(bytes))? {
            0 => return Err(ErrorKind::WriteZero.into()),
            n => bytes = bytes.get(n..).unwrap_or_default(),
        }
    }
    again(|| to.flush())
}

#[cfg(test)]
pub(super) mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::io::{Read, Write};

    /// What the system may say for a moment.
    fn refusals() -> [io::Error; 3] {
        let no_memory = if cfg!(target_os = "macos") { 55 } else { 105 };
        [
            io::Error::from_raw_os_error(no_memory),
            ErrorKind::WouldBlock.into(),
            ErrorKind::Interrupted.into(),
        ]
    }

    /// A stream that refuses every other time, and takes or gives three bytes then.
    #[derive(Default)]
    pub(in crate::cmd) struct Refuses {
        pub(in crate::cmd) bytes: Vec<u8>,
        turns: usize,
    }

    impl Refuses {
        fn turn(&mut self) -> io::Result<()> {
            self.turns += 1;
            let all = refusals();
            let nth = (self.turns / 2) % all.len();
            match self.turns % 2 {
                1 => Err(all.into_iter().nth(nth).unwrap()),
                _ => Ok(()),
            }
        }
    }

    impl Write for Refuses {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.turn()?;
            let some = bytes.get(..3).unwrap_or(bytes);
            self.bytes.extend_from_slice(some);
            Ok(some.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.turn()
        }
    }

    impl Read for Refuses {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.turn()?;
            let n = self.bytes.len().min(3);
            buf.get_mut(..n).unwrap().copy_from_slice(&self.bytes[..n]);
            self.bytes.drain(..n);
            Ok(n)
        }
    }

    #[test]
    fn nothing_is_lost_of_what_is_refused_for_a_moment() {
        let mut to = Refuses::default();
        write_all(&mut to, b"one, two, three").unwrap();
        assert_eq!(to.bytes, b"one, two, three");
        let gone = again(|| Err::<(), _>(ErrorKind::BrokenPipe.into())).unwrap_err();
        assert_eq!(gone.kind(), ErrorKind::BrokenPipe);
    }
}
