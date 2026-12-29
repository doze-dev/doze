//! A container's byte stream (`run`'s attach, `exec`, `logs`) carried to this run's output: as it is with a
//! terminal, else in Docker's frames (a byte for which stream, three zeros, a big-endian length), split onto stdout
//! and stderr. Standard input goes the other way when asked; the terminal is put in raw mode while a container has
//! one, and its size is kept. A thread reads the stream, so this one writes and can look at Ctrl-C meanwhile.
//!
//! `-o json` writes each line as a `LogLine` document (NDJSON) in place of the bytes; `-q` writes nothing.

use super::Run;
use super::since::Since;
use super::way_out::{Answers, Way, WayOut, ctrl_c};
use crate::out::{SCHEMA, text};
use doze_containers_view::{Line, verbs};
use doze_os::local::LocalStream;
use std::io::{self, Read, Write};
use std::sync::mpsc;
use std::time::Duration;

/// How often the loop looks at Ctrl-C and the terminal's size while output is quiet.
const TICK: Duration = Duration::from_millis(100);
/// How much of the first output is kept: what an engine wrote in place of a process that could not start.
const FIRST: usize = 512;

/// What carrying a stream needs to know.
pub(crate) struct How {
    /// The container's (or the command's) terminal: bytes as they are, no frames.
    pub tty: bool,
    /// Standard input to the stream.
    pub stdin: bool,
    /// Only its output matters (`logs -f`), so it ends when the reader goes, before there is more to write. What a
    /// command does (`run`, `exec`) goes on until its output has nowhere to go.
    pub reads: bool,
    /// With keys that go to the container: whether the engine still answers for the session ([`super::way_out`]).
    pub answers: Option<Answers>,
    /// Only the lines from then on (`logs --since`).
    pub since: Option<Since>,
}

/// The exit code of a run whose reader went away before it ended: a program's that a closed pipe ended (128 + SIGPIPE),
/// as Docker's `logs` and `exec` have.
pub(crate) const READER_GONE: u8 = 141;

/// How the carrying ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Over {
    /// The stream ended.
    Ended,
    /// The person left it, by Ctrl-C.
    Left,
    /// The person left it, by Ctrl-C, once the engine did not answer.
    Unanswered,
    /// Nobody reads this run's output any more: the container or its command may still run.
    ReaderGone,
}

/// What was carried.
pub(crate) struct Carried {
    /// The first of the output.
    pub first: Vec<u8>,
    pub over: Over,
}

/// What the loop is asked to do between chunks.
pub(crate) enum Tick {
    /// Ctrl-C was pressed: told of each press.
    Interrupted,
    /// Time goes by.
    Passing,
    /// The terminal is now this size.
    Resized(u16, u16),
}

/// What the loop does after a [`Tick`].
pub(crate) enum Next {
    Go,
    /// Goes on, this said on standard error first.
    Say(Line),
    /// Carries no more.
    Leave,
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
    writeln!(x.io.out, "{}", text(doc, false))?;
    x.io.out.flush()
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
    let to: &mut dyn Write = if which == 2 {
        &mut *x.io.err
    } else {
        &mut *x.io.out
    };
    to.write_all(bytes).and_then(|()| to.flush())
}

/// Whether the container has a terminal, and what is held of its output between two reads.
type Shown<'a> = (
    bool,
    &'a mut Frames,
    &'a mut Option<Lines>,
    &'a mut Option<Since>,
);

/// `bytes` of the stream written where they go: taken out of Docker's frames unless the container has a terminal.
fn show(
    x: &mut Run<'_, '_>,
    (tty, frames, lines, since): Shown<'_>,
    bytes: &[u8],
) -> io::Result<()> {
    let mut got = Vec::new();
    let mut take = |which, body: &[u8]| {
        let new = since.as_mut().map(|s| s.feed(which, body));
        got.push((which, new.unwrap_or_else(|| body.to_vec())));
    };
    match tty {
        true => take(1, bytes),
        false => frames.feed(bytes, &mut take),
    }
    got.into_iter()
        .try_for_each(|(which, body)| write(x, lines, which, &body))
}

/// Standard input to `stream` on a thread of its own, until it ends (then the stream's input is closed); `pressed` is told
/// of each Ctrl-C in it.
fn pump(x: &Run<'_, '_>, stream: &LocalStream, pressed: mpsc::Sender<()>) {
    let (Some(mut input), Ok(mut to)) = (x.io.host.stdin(), stream.try_clone()) else {
        return;
    };
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = input.read(&mut chunk) {
            let typed = chunk.get(..n).unwrap_or_default();
            if ctrl_c(typed) {
                let _ = pressed.send(());
            }
            if n == 0 || to.write_all(typed).is_err() {
                break;
            }
        }
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
}

/// What `tick` answers, done; whether to go on.
fn go_on(x: &mut Run<'_, '_>, next: Next) -> bool {
    if let Next::Say(line) = &next
        && !x.mode.quiet
        && !x.mode.v2
    {
        let said = x.mode.err().block(std::slice::from_ref(line));
        let _ = write!(x.io.err, "{said}");
    }
    !matches!(next, Next::Leave)
}

/// Looks for the way out of a session; whether to go on.
fn stays(x: &mut Run<'_, '_>, way_out: &mut Option<WayOut>, wrote: bool) -> bool {
    let size = x.io.host.terminal_size();
    match way_out.as_mut().map(|w| w.look(wrote, size)) {
        Some(Way::Leave) => return false,
        Some(Way::Tell) => {
            let said = x.mode.err().block(&[verbs::no_answer_leave()]);
            // In raw mode a new line does not go back to the first column by itself.
            let _ = write!(x.io.err, "\r\n{}", said.replace('\n', "\r\n"));
            let _ = x.io.err.flush();
        }
        Some(Way::Go) | None => {}
    }
    true
}

/// `stream`'s bytes as they come, read on a thread of its own until it ends.
fn coming(mut from: LocalStream) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 16 << 10];
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 || tx.send(buf.get(..n).unwrap_or_default().to_vec()).is_err() {
                break;
            }
        }
    });
    rx
}

/// Tells `tick` of the terminal's size when it is another than `size`.
fn resized(x: &Run<'_, '_>, size: &mut Option<(u16, u16)>, tick: &mut dyn FnMut(Tick) -> Next) {
    let now = x.io.host.terminal_size();
    if now.is_some() && now != *size {
        *size = now;
        if let Some((cols, rows)) = now {
            tick(Tick::Resized(cols, rows));
        }
    }
}

/// Carries `stream` until it ends; `tick` is told of Ctrl-C (when `watch` takes it over), of a new terminal size and of
/// time that goes by, and says whether to go on.
pub(crate) fn carry(
    x: &mut Run<'_, '_>,
    stream: LocalStream,
    how: How,
    watch: bool,
    tick: &mut dyn FnMut(Tick) -> Next,
) -> Carried {
    // Keys go to the container as they are typed; with no input of its own (`-t` alone) Ctrl-C stays this run's.
    let keys = how.tty && how.stdin;
    let _raw = (keys && x.io.term.stdin).then(|| x.io.host.raw_terminal());
    let (pressed, presses) = mpsc::channel();
    if how.stdin {
        pump(x, &stream, pressed);
    }
    let mut way_out = how
        .answers
        .filter(|_| keys)
        .map(|a| WayOut::new(presses, a));
    let rx = coming(stream);
    let interrupted = (watch && !keys).then(|| x.io.host.interrupt());
    let (mut first, mut frames) = (Vec::new(), Frames::default());
    let mut lines = x.mode.v2.then(Lines::default);
    let (mut size, mut over, mut since) = (None, Over::Ended, how.since);
    loop {
        let mut wrote = false;
        match rx.recv_timeout(TICK) {
            Ok(bytes) => {
                wrote = true;
                if first.len() < FIRST {
                    first.extend_from_slice(&bytes);
                }
                if show(x, (how.tty, &mut frames, &mut lines, &mut since), &bytes).is_err() {
                    over = Over::ReaderGone;
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if how.reads && !x.mode.quiet && x.io.host.reader_gone() {
                    over = Over::ReaderGone;
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !stays(x, &mut way_out, wrote) {
            over = Over::Unanswered;
            break;
        }
        let pressed = interrupted.as_ref().is_some_and(|pressed| pressed());
        let next = tick(match pressed {
            true => Tick::Interrupted,
            false => Tick::Passing,
        });
        if !go_on(x, next) {
            over = Over::Left;
            break;
        }
        if how.tty {
            resized(x, &mut size, tick);
        }
    }
    for (which, rest) in since.iter_mut().flat_map(Since::rest) {
        let _ = write(x, &mut lines, which, &rest);
    }
    if let Some(l) = lines {
        l.finish(x);
    }
    Carried { first, over }
}

#[cfg(test)]
mod tests {
    use super::*;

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
