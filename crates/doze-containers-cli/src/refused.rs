//! Standard output that sends nothing twice. macOS sends a long write to a socket in parts, and may refuse a later one for
//! want of memory: the whole write fails then, and nobody knows how much of it went. What was refused is never written
//! again, here or by a buffer above, which would try once more as the program ends. An output that is only full is waited for,
//! also when whoever shares it made it so that it never waits by itself.

use std::io::{self, ErrorKind, Write};
use std::time::Duration;

/// Whether `e`, of a write, says that nothing was written: what was written before a wait is told as written.
pub(crate) fn wrote_nothing(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

/// How long until an output that was full is asked again, at first and at most.
const PAUSES: (Duration, Duration) = (Duration::from_millis(1), Duration::from_millis(20));

/// A writer that waits for as long as it is full, and takes nothing more once a write was refused.
#[derive(Debug)]
pub struct Unrepeated<W> {
    to: W,
    refused: Option<ErrorKind>,
}

impl<W: Write> Unrepeated<W> {
    /// `to`, which must hold nothing back itself.
    pub fn new(to: W) -> Unrepeated<W> {
        Unrepeated { to, refused: None }
    }

    fn once<T>(&mut self, mut what: impl FnMut(&mut W) -> io::Result<T>) -> io::Result<T> {
        if let Some(why) = self.refused {
            return Err(why.into());
        }
        let (mut pause, most) = PAUSES;
        loop {
            match what(&mut self.to) {
                Err(e) if wrote_nothing(&e) => {
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(most);
                }
                Err(e) => {
                    self.refused = Some(e.kind());
                    return Err(e);
                }
                done => return done,
            }
        }
    }
}

impl<W: Write> Write for Unrepeated<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.once(|to| to.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.once(Write::flush)
    }
}

/// This process's standard output, with no buffer.
#[must_use]
pub fn stdout() -> Unrepeated<Box<dyn Write>> {
    // Not Rust's own: that one keeps the end of a line, and writes it again at the end of the process.
    #[cfg(unix)]
    if let Ok(fd) = std::os::fd::AsFd::as_fd(&io::stdout()).try_clone_to_owned() {
        return Unrepeated::new(Box::new(std::fs::File::from(fd)));
    }
    // There is none, or it is Windows' console, which takes its text through Rust alone.
    Unrepeated::new(Box::new(io::stdout()))
}

/// Writes `text` on standard error when it can be: `eprintln!` is a panic there on a terminal that has gone.
pub fn to_stderr(text: &str) {
    let _ = io::stderr().write_all(text.as_bytes());
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::io::{BufWriter, LineWriter};

    /// As macOS sends to a socket: two bytes go, and then the write is refused, once.
    struct Partly<'a>(&'a mut Vec<u8>, bool);

    impl Write for Partly<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.1, false) {
                self.0.extend_from_slice(bytes.get(..2).unwrap());
                return Err(io::Error::other("no memory"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A pipe that never waits, read more slowly than it is filled.
    #[cfg(unix)]
    #[test]
    fn an_output_that_is_only_full_gets_every_line() {
        let (from, to) = std::os::unix::net::UnixStream::pair().unwrap();
        to.set_nonblocking(true).unwrap();
        let reader = std::thread::spawn(move || {
            let (mut from, mut all, mut buf) = (from, Vec::new(), [0; 4096]);
            loop {
                std::thread::sleep(Duration::from_micros(200));
                match io::Read::read(&mut from, &mut buf).unwrap() {
                    0 => return all,
                    n => all.extend_from_slice(buf.get(..n).unwrap()),
                }
            }
        });
        let mut out = BufWriter::new(Unrepeated::new(to));
        let mut sent = String::new();
        for n in 0..60_000 {
            let line = format!("line {n}\n");
            out.write_all(line.as_bytes()).unwrap();
            sent.push_str(&line);
        }
        out.flush().unwrap();
        drop(out);
        assert!(reader.join().unwrap() == sent.as_bytes());
    }

    #[test]
    fn what_was_refused_is_not_written_again_as_the_program_ends() {
        let mut went = Vec::new();
        let mut out = BufWriter::new(Unrepeated::new(Partly(&mut went, true)));
        out.write_all(b"one line\n").unwrap();
        assert!(out.flush().is_err() && out.flush().is_err());
        drop(out);
        assert_eq!(went, b"on");
        let mut went = Vec::new();
        let mut out = LineWriter::new(Unrepeated::new(Partly(&mut went, true)));
        out.write_all(b"no end").unwrap();
        assert!(out.flush().is_err());
        drop(out);
        assert_eq!(went, b"no");
    }
}
