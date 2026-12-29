//! A container's byte stream (`run`'s attach, `exec`, `logs`) carried to this run's output: as it is with a
//! terminal, else in Docker's frames (a byte for which stream, three zeros, a big-endian length), split onto stdout
//! and stderr. Standard input goes the other way when asked; the terminal is put in raw mode while a container has
//! one, and its size is kept. A thread reads the stream, so this one writes and can look at Ctrl-C meanwhile.
//!
//! `-o json` writes each line as a `LogLine` document (NDJSON) in place of the bytes; `-q` writes nothing.

use super::Run;
use crate::out::{SCHEMA, text};
use doze_os::local::LocalStream;
use std::io::{self, Read, Write};
use std::sync::mpsc;
use std::time::Duration;

/// How often the loop looks at Ctrl-C and the terminal's size while output is quiet.
const TICK: Duration = Duration::from_millis(100);
/// How much of the first output is kept: what an engine wrote in place of a process that could not start.
const FIRST: usize = 512;

/// What carrying a stream needs to know.
#[derive(Debug, Clone, Copy)]
pub(crate) struct How {
    /// The container's (or the command's) terminal: bytes as they are, no frames.
    pub tty: bool,
    /// Standard input to the stream.
    pub stdin: bool,
}

/// What the loop is asked to do between chunks.
pub(crate) enum Tick {
    /// Ctrl-C was pressed (once).
    Interrupted,
    /// The terminal is now this size.
    Resized(u16, u16),
    /// Standard output takes nothing any more (once): what it went to has ended.
    Unread,
}

/// Docker's frames, taken apart as they come; anything that is not a frame at the start (an engine's sentence in
/// place of a process) is passed on whole, as stderr.
#[derive(Default)]
struct Frames {
    held: Vec<u8>,
    raw: bool,
}

impl Frames {
    fn feed(&mut self, bytes: &[u8], each: &mut impl FnMut(u8, &[u8])) {
        if self.raw {
            each(2, bytes);
            return;
        }
        self.held.extend_from_slice(bytes);
        loop {
            let Some(head) = self.held.get(..8) else {
                if self.held.first().is_some_and(|b| *b > 2) {
                    self.raw = true;
                    each(2, &std::mem::take(&mut self.held));
                }
                return;
            };
            if head.first().is_some_and(|b| *b > 2) || head.get(1..4) != Some(&[0, 0, 0]) {
                self.raw = true;
                each(2, &std::mem::take(&mut self.held));
                return;
            }
            let len = head
                .get(4..8)
                .and_then(|b| <[u8; 4]>::try_from(b).ok())
                .map_or(0, u32::from_be_bytes);
            let end = 8 + usize::try_from(len).unwrap_or(usize::MAX - 8);
            let Some(body) = self.held.get(8..end) else {
                return;
            };
            each(head.first().copied().unwrap_or(1), body);
            self.held.drain(..end);
        }
    }
}

/// Lines held until whole, for `-o json`.
#[derive(Default)]
struct Lines {
    out: Vec<u8>,
    err: Vec<u8>,
}

fn json_line(x: &mut Run<'_, '_>, which: u8, line: &[u8]) -> io::Result<()> {
    let line = String::from_utf8_lossy(line);
    let doc = serde_json::json!({
        "schema": SCHEMA,
        "kind": "LogLine",
        "source": if which == 2 { "stderr" } else { "stdout" },
        "text": line.trim_end_matches(['\n', '\r']),
    });
    writeln!(x.io.out, "{}", text(doc, false))
}

impl Lines {
    fn feed(&mut self, x: &mut Run<'_, '_>, which: u8, bytes: &[u8]) -> io::Result<()> {
        let held = if which == 2 {
            &mut self.err
        } else {
            &mut self.out
        };
        held.extend_from_slice(bytes);
        while let Some(at) = held.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = held.drain(..=at).collect();
            json_line(x, which, &line)?;
        }
        Ok(())
    }

    fn finish(self, x: &mut Run<'_, '_>) {
        for (which, rest) in [(1, self.out), (2, self.err)] {
            if !rest.is_empty() {
                let _ = json_line(x, which, &rest);
            }
        }
    }
}

/// Writes `bytes` where they belong. `Err`: standard output takes nothing any more.
fn write(
    x: &mut Run<'_, '_>,
    lines: &mut Option<Lines>,
    which: u8,
    bytes: &[u8],
) -> io::Result<()> {
    if x.mode.quiet && which != 2 {
        return Ok(());
    }
    if let Some(l) = lines {
        return l.feed(x, which, bytes);
    }
    if which == 2 {
        let _ = x.io.err.write_all(bytes).and_then(|()| x.io.err.flush());
        return Ok(());
    }
    x.io.out.write_all(bytes)?;
    x.io.out.flush()
}

/// Writes what came: as it is, or taken out of its `frames`.
fn put(
    x: &mut Run<'_, '_>,
    lines: &mut Option<Lines>,
    frames: Option<&mut Frames>,
    bytes: &[u8],
) -> io::Result<()> {
    let Some(frames) = frames else {
        return write(x, lines, 1, bytes);
    };
    let mut got = Vec::new();
    frames.feed(bytes, &mut |which, body| got.push((which, body.to_vec())));
    got.iter()
        .try_for_each(|(which, body)| write(x, lines, *which, body))
}

/// Standard input to `stream` on a thread of its own, until it ends (then the stream's input is closed).
fn pump(x: &Run<'_, '_>, stream: &LocalStream) {
    let (Some(mut input), Ok(mut to)) = (x.io.host.stdin(), stream.try_clone()) else {
        return;
    };
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = input.read(&mut chunk) {
            if n == 0 || to.write_all(chunk.get(..n).unwrap_or_default()).is_err() {
                break;
            }
        }
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
}

/// Carries `stream` until it ends; `tick` is told of Ctrl-C (when `watch` takes it over) and of a new terminal
/// size, and says whether to go on. Gives back the first of the output.
pub(crate) fn carry(
    x: &mut Run<'_, '_>,
    stream: LocalStream,
    how: How,
    watch: bool,
    tick: &mut dyn FnMut(Tick) -> bool,
) -> Vec<u8> {
    let _raw = if how.tty && x.io.term.stdin {
        x.io.host.raw_terminal()
    } else {
        None
    };
    if how.stdin {
        pump(x, &stream);
    }
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let mut from = stream;
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 16 << 10];
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 || tx.send(buf.get(..n).unwrap_or_default().to_vec()).is_err() {
                break;
            }
        }
    });
    let interrupted = if watch && !how.tty {
        Some(x.io.host.interrupt())
    } else {
        None
    };
    let (mut first, mut frames, mut said) = (Vec::new(), Frames::default(), false);
    let mut lines = x.mode.v2.then(Lines::default);
    let (mut size, mut unread, mut told) = (None, false, false);
    loop {
        match rx.recv_timeout(TICK) {
            Ok(bytes) => {
                if first.len() < FIRST {
                    first.extend_from_slice(&bytes);
                }
                if !unread {
                    let frames = (!how.tty).then_some(&mut frames);
                    unread = put(x, &mut lines, frames, &bytes).is_err();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !said && interrupted.as_ref().is_some_and(|raised| raised()) {
            said = true;
            if !tick(Tick::Interrupted) {
                break;
            }
        }
        if how.tty {
            let now = x.io.host.terminal_size();
            // It had one: the terminal has gone, and to ask again and again starts a program each time (`tput`).
            unread |= now.is_none() && size.is_some();
            if now.is_some() && now != size {
                size = now;
                if let Some((cols, rows)) = now {
                    tick(Tick::Resized(cols, rows));
                }
            }
        }
        // Where the container has a terminal, it is this one that is gone: the session is over, as with a hang-up.
        if unread && !told {
            told = true;
            if !tick(Tick::Unread) || how.tty {
                break;
            }
        }
    }
    if let Some(l) = lines {
        l.finish(x);
    }
    first
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::out::Mode;
    use crate::{Globals, Host, Io, Terminals};
    use doze_containers_view::Invocation;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Takes one write, and nothing more: a terminal that goes, a pipe whose reader ends.
    struct Goes(usize);

    impl Write for Goes {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            match self.0 {
                0 => {
                    self.0 = 1;
                    Ok(bytes.len())
                }
                _ => Err(io::Error::from_raw_os_error(5)),
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A machine whose terminal has a size the first `0` times it is asked.
    struct Sized(AtomicUsize);

    impl Host for Sized {
        fn var(&self, _: &str) -> Option<String> {
            None
        }
        fn terminal_size(&self) -> Option<(u16, u16)> {
            let left = self.0.load(Ordering::SeqCst);
            self.0.store(left.saturating_sub(1), Ordering::SeqCst);
            (left > 0).then_some((80, 24))
        }
    }

    /// Carries a stream that never ends by itself, and gives what the loop was told.
    fn told(tty: bool, writes: &[&[u8]], sizes: usize, goes: usize, on: bool) -> Vec<&'static str> {
        let (mut engine, ours) = UnixStream::pair().unwrap();
        let host = Sized(AtomicUsize::new(sizes));
        let (mut out, mut err) = (Goes(goes), io::sink());
        let mut io = Io {
            host: &host,
            out: &mut out,
            err: &mut err,
            term: Terminals::default(),
            home: "/nowhere".into(),
            version: "0",
        };
        let mode = Mode::new(None, &Globals::default(), &io);
        let mut x = Run {
            io: &mut io,
            mode: &mode,
            inv: &Invocation::DZC,
        };
        for bytes in writes {
            engine.write_all(bytes).unwrap();
        }
        let mut engine = Some(engine);
        let mut said = Vec::new();
        let how = How { tty, stdin: false };
        carry(&mut x, ours.into(), how, false, &mut |tick| {
            said.push(match tick {
                Tick::Interrupted => "interrupted",
                Tick::Resized(..) => "resized",
                Tick::Unread => {
                    // One that goes on does so until the container is done.
                    engine.take();
                    "unread"
                }
            });
            on
        });
        said
    }

    #[test]
    fn a_session_ends_with_the_terminal_it_is_on() {
        // It takes nothing any more, and says so when it is written to.
        let web: &[u8] = b"/ # ";
        assert_eq!(
            told(true, &[web], usize::MAX, 1, true),
            ["resized", "unread"]
        );
        // Nothing is written to it: it has no size any more.
        assert_eq!(told(true, &[], 2, 0, true), ["resized", "unread"]);
    }

    #[test]
    fn output_that_nobody_reads_ends_a_follow_and_not_a_run() {
        let line: &[u8] = &[1, 0, 0, 0, 0, 0, 0, 2, b'x', b'\n'];
        assert_eq!(told(false, &[line], 0, 1, false), ["unread"]);
        assert_eq!(told(false, &[line, line], 0, 1, true), ["unread"]);
    }

    fn split(chunks: &[&[u8]]) -> Vec<(u8, String)> {
        let mut f = Frames::default();
        let mut got = Vec::new();
        for c in chunks {
            f.feed(c, &mut |w, b| {
                got.push((w, String::from_utf8_lossy(b).into_owned()))
            });
        }
        got
    }

    #[test]
    fn frames_are_split_onto_their_streams_across_any_chunking() {
        let mut b = vec![1, 0, 0, 0, 0, 0, 0, 3];
        b.extend_from_slice(b"abc");
        b.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 2, b'x', b'y']);
        let (a, rest) = b.split_at(5);
        assert_eq!(
            split(&[a, rest]),
            [(1, "abc".to_owned()), (2, "xy".to_owned())]
        );
    }

    #[test]
    fn an_engines_sentence_in_place_of_frames_is_passed_on_as_stderr() {
        let said = b"exec: \"nope\": executable file not found in $PATH\n";
        assert_eq!(
            split(&[said]),
            [(2, String::from_utf8_lossy(said).into_owned())]
        );
        assert_eq!(split(&[b"ok"]), [(2, "ok".to_owned())]);
    }
}
