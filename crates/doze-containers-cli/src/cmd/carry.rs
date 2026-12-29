//! A container's byte stream (`run`'s attach, `exec`, `logs`) carried to this run's output: as it is with a
//! terminal, else in Docker's frames (a byte for which stream, three zeros, a big-endian length), split onto stdout
//! and stderr. Standard input goes the other way when asked; the terminal is put in raw mode while a container has
//! one, and its size is kept. A thread reads the stream, so this one writes and can look at Ctrl-C meanwhile. It reads no
//! further than [`AHEAD`] pieces before they are written: when nobody takes them the engine holds the program up.
//!
//! `-o json` writes each line as a `LogLine` document (NDJSON) in place of the bytes; `-q` writes nothing.

use super::Run;
use super::begins::{Begins, PATIENCE};
use super::losses::Losses;
use super::moment;
use super::since::Since;
use super::way_out::{Answers, Way, WayOut, ctrl_c};
use crate::Signal;
use crate::out::{SCHEMA, text};
use doze_containers_view::{Line, verbs};
use doze_os::local::LocalStream;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

/// How often the loop looks at Ctrl-C and the terminal's size while output is quiet.
pub(crate) const TICK: Duration = Duration::from_millis(100);
/// How much of the first output is kept: what an engine wrote in place of a process that could not start.
const FIRST: usize = 512;
/// How much of the stream is read at a time.
const PIECE: usize = 16 << 10;
/// How many pieces are read before they are written.
const AHEAD: usize = 16;

/// What carrying a stream needs to know.
pub(crate) struct How {
    /// The container's (or the command's) terminal: bytes as they are, no frames.
    pub tty: bool,
    /// Standard input to the stream.
    pub stdin: bool,
    /// Only its output matters (`logs -f`), so it ends when the reader goes, before there is more to write. What a
    /// command does (`run`, `exec`) goes on until its output has nowhere to go.
    pub reads: bool,
    /// Whether the engine answers for the session: asked after a Ctrl-C when keys go to the container ([`super::way_out`]),
    /// else when nothing comes at first ([`super::begins`]).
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
    /// This run was told to end, from outside or by its terminal's end.
    Told(Signal),
    /// The person left it, by Ctrl-C, once the engine did not answer.
    Unanswered,
    /// Nobody reads this run's output any more: the container or its command may still run.
    ReaderGone,
    /// This run's output could not be written, as [`Carried::cut`] says: the same.
    Unwritten,
}

/// What asks this run to end ([`crate::Host::signals`]). Taken over once for the whole of a run: a signal that comes twice
/// before one of these is looked at ends the process.
pub(crate) type Came = Box<dyn Fn() -> Option<Signal>>;

/// What was carried.
pub(crate) struct Carried {
    /// What was taken over, for as long as something is still waited for.
    pub came: Option<Came>,
    /// The keys that leave a session with a terminal (ctrl-p ctrl-q) were typed: the engine ends its output then.
    pub detached: bool,
    /// Not all of the output came, or of the input went: what is known of why.
    pub cut: Option<Cut>,
    /// The engine said among the output that some is missing (looked for in a log alone).
    pub missing: bool,
    /// The first of the output.
    pub first: Vec<u8>,
    pub over: Over,
}

/// What did not come through whole, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cut {
    Output(String),
    Input(String),
}

/// What the loop is asked to do between chunks.
pub(crate) enum Tick {
    /// Ctrl-C was pressed, or this run was told to end: told of each.
    Told(Signal),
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

    /// The beginning of a piece whose rest never came; whether there was one.
    fn rest(&mut self, each: &mut impl FnMut(u8, &[u8])) -> bool {
        let held = std::mem::take(&mut self.held);
        if let (Some(which), Some(body)) = (held.first(), held.get(8..)) {
            each(*which, body);
        }
        !held.is_empty()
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
    moment::write_all(x.io.out, format!("{}\n", text(doc, false)).as_bytes())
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
    moment::write_all(to, bytes)
}

/// What is held of a stream's output between two reads.
struct Output {
    /// The container has a terminal: its bytes are in no frames.
    tty: bool,
    first: Vec<u8>,
    frames: Frames,
    lines: Option<Lines>,
    since: Option<Since>,
    /// What the engine says is missing, for a log.
    losses: Option<Losses>,
    /// Why the stream broke.
    cut: Option<String>,
}

impl Output {
    /// `bytes` of the stream written where they go.
    fn show(&mut self, x: &mut Run<'_, '_>, bytes: &[u8]) -> io::Result<()> {
        if self.first.len() < FIRST {
            self.first.extend_from_slice(bytes);
        }
        let Output {
            frames,
            lines,
            since,
            losses,
            ..
        } = self;
        if self.tty {
            let new = since.as_mut().map(|s| s.feed(bytes));
            let new = new.as_deref().unwrap_or(bytes);
            if let Some(l) = losses {
                l.feed(new);
            }
            return write(x, lines, 1, new);
        }
        let mut done = Ok(());
        frames.feed(bytes, &mut |which, body| {
            let new = since.as_ref().map_or(body, |s| s.judged(body));
            if let Some(l) = losses {
                l.piece(new);
            }
            if done.is_ok() {
                done = write(x, lines, which, new);
            }
        });
        done
    }

    /// The last of it, now that no more comes. `ended`: by itself.
    fn over(&mut self, x: &mut Run<'_, '_>, ended: bool) {
        let lines = &mut self.lines;
        let begun = self.frames.rest(&mut |which, body| {
            let _ = write(x, lines, which, body);
        });
        if begun && ended && self.cut.is_none() {
            self.cut = Some("it ended in the middle of a piece".to_owned());
        }
        if let Some(rest) = self.since.as_mut().map(Since::rest) {
            let _ = write(x, &mut self.lines, 1, &rest);
        }
        if let Some(l) = self.lines.take() {
            l.finish(x);
        }
    }
}

/// Whether `typed` at a terminal ends a session by ctrl-p ctrl-q; `last`: the key before it.
fn detaches(last: &mut u8, typed: &[u8]) -> bool {
    typed
        .iter()
        .any(|key| (std::mem::replace(last, *key), *key) == (0x10, 0x11))
}

/// What is known of standard input.
#[derive(Debug, Default)]
struct Input {
    /// The keys that leave the session were typed.
    detached: AtomicBool,
    /// It was typed at a terminal, and has ended: a raw terminal ends only when it goes.
    gone: AtomicBool,
    /// Why not all of it was read, or sent.
    cut: OnceLock<String>,
}

/// Whether `e`, of a write, only says that nobody reads on (`yes | dzc exec -i web head`).
fn unread(e: &io::Error) -> bool {
    use io::ErrorKind::{BrokenPipe, ConnectionReset, NotConnected};
    matches!(e.kind(), BrokenPipe | ConnectionReset | NotConnected)
}

/// Standard input to `stream` on a thread of its own, until it ends (then the stream's input is closed); `pressed` is told
/// of each Ctrl-C in it, and `seen` of the rest. `keys`: it is typed at a terminal (`raw`: in raw mode) into one of the container's. Anywhere
/// else it is data, in which the keys that leave a session mean nothing.
fn pump(
    x: &Run<'_, '_>,
    stream: &LocalStream,
    (keys, raw): (bool, bool),
    (pressed, seen): (mpsc::Sender<()>, Arc<Input>),
) {
    let (Some(mut input), Ok(mut to)) = (x.io.host.stdin(), stream.try_clone()) else {
        return;
    };
    let typed_in = x.io.term.stdin;
    std::thread::spawn(move || {
        let (mut chunk, mut last) = ([0u8; 8192], 0);
        let cut = loop {
            let read = moment::read(&mut input, &mut chunk);
            // A terminal that closes ends, or fails every read. One that is not raw also ends by ctrl-d.
            if keys && (read.is_err() || raw && matches!(read, Ok(0))) {
                seen.gone.store(true, Ordering::SeqCst);
                // The session ends for that, which is seen before the end of its input is: a shell ends for the second.
                std::thread::sleep(TICK * 3);
                break None;
            }
            let n = match read {
                Ok(n) => n,
                Err(e) => break (!typed_in).then_some(e),
            };
            let typed = chunk.get(..n).unwrap_or_default();
            if ctrl_c(typed) {
                let _ = pressed.send(());
            }
            if keys && detaches(&mut last, typed) {
                seen.detached.store(true, Ordering::SeqCst);
            }
            if n == 0 {
                break None;
            }
            if let Err(e) = to.write_all(typed) {
                break Some(e).filter(|e| !unread(e));
            }
        };
        if let Some(e) = cut {
            let _ = seen.cut.set(e.to_string());
        }
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
}

/// What `tick` answers, done; whether to go on.
pub(crate) fn go_on(x: &mut Run<'_, '_>, next: Next) -> bool {
    if let Next::Say(line) = &next
        && !x.mode.quiet
        && !x.mode.v2
    {
        let said = x.mode.err().block(std::slice::from_ref(line));
        let _ = write!(x.io.err, "{said}");
    }
    !matches!(next, Next::Leave)
}

/// Tells `tick` of `came`, or that time goes by: why nothing more is waited for, if so. `keys`: Ctrl-C is typed into the
/// container, so whatever comes from outside ends this run, as the end of its terminal always does.
pub(crate) fn heeds(
    x: &mut Run<'_, '_>,
    came: Option<Signal>,
    keys: bool,
    tick: &mut dyn FnMut(Tick) -> Next,
) -> Option<Over> {
    if let Some(signal) = came.filter(|s| keys || *s == Signal::HangUp) {
        return Some(Over::Told(signal));
    }
    let next = tick(came.map_or(Tick::Passing, Tick::Told));
    (!go_on(x, next)).then_some(Over::Left)
}

/// What looks after a session.
enum After {
    Keys(WayOut),
    Beginning(Begins),
}

/// Looks for the way out of a session; whether to go on.
fn stays(x: &mut Run<'_, '_>, after: &mut After, wrote: bool) -> bool {
    let host = x.io.host;
    let size = || host.terminal_size().filter(is_one);
    let (way, tell) = match after {
        After::Keys(w) => (w.look(wrote, &size), verbs::no_answer_leave()),
        After::Beginning(b) => (b.look(wrote, &size), verbs::no_answer_waits(PATIENCE)),
    };
    let line = match way {
        Way::Leave => return false,
        Way::Go => return true,
        Way::Tell => tell,
        Way::Back => verbs::answers_again(),
    };
    if x.mode.quiet || x.mode.v2 {
        return true;
    }
    let said = x.mode.err().block(&[line]);
    if matches!(after, After::Beginning(_)) {
        let _ = write!(x.io.err, "{said}");
        return true;
    }
    // In raw mode a new line does not go back to the first column by itself.
    let _ = write!(x.io.err, "\r\n{}", said.replace('\n', "\r\n"));
    let _ = x.io.err.flush();
    true
}

/// `stream`'s bytes as they come, read on a thread of its own until it ends, or breaks: that is said last. `fed`: input is
/// sent on it too, of which some may be unread when the engine closes it, and Linux calls such an end a reset.
fn coming(mut from: impl Read + Send + 'static, fed: bool) -> mpsc::Receiver<io::Result<Vec<u8>>> {
    let (tx, rx) = mpsc::sync_channel(AHEAD);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; PIECE];
        loop {
            let piece = match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => Ok(buf.get(..n).unwrap_or_default().to_vec()),
                Err(e) if fed && e.kind() == io::ErrorKind::ConnectionReset => break,
                Err(e) => Err(e),
            };
            let broke = piece.is_err();
            if tx.send(piece).is_err() || broke {
                break;
            }
        }
    });
    rx
}

/// Whether it is a size a container's terminal can have.
fn is_one((cols, rows): &(u16, u16)) -> bool {
    *cols > 0 && *rows > 0
}

/// Tells `tick` of the terminal's size when it is another than `size`. `false`: the terminal has gone, for it had one and has
/// none any more, or nobody is at its other end, which nothing else says to a run that hears no hang-up (`nohup`).
fn resized(
    x: &Run<'_, '_>,
    size: &mut Option<(u16, u16)>,
    tick: &mut dyn FnMut(Tick) -> Next,
) -> bool {
    let now = x.io.host.terminal_size();
    if now.is_some() && now != *size {
        *size = now;
        if let Some((cols, rows)) = now.filter(is_one) {
            tick(Tick::Resized(cols, rows));
        }
    }
    let nobody = x.io.term.stdout && x.io.host.reader_gone();
    !nobody && (now.is_some() || size.is_none())
}

/// Writes what comes next of a stream, waiting a [`TICK`] for it: whether something was written, or why it is over. `quits`:
/// a reader that goes ends it, though there is nothing to write.
fn turn(
    x: &mut Run<'_, '_>,
    rx: &mpsc::Receiver<io::Result<Vec<u8>>>,
    output: &mut Output,
    quits: bool,
) -> Result<bool, Over> {
    match rx.recv_timeout(TICK) {
        Ok(Err(e)) => {
            output.cut = Some(e.to_string());
            Err(Over::Ended)
        }
        Ok(Ok(bytes)) => match output.show(x, &bytes) {
            Ok(()) => Ok(true),
            Err(e) if unread(&e) => Err(Over::ReaderGone),
            // A terminal refuses only once it has gone.
            Err(_) if x.io.term.stdout => Err(Over::Told(Signal::HangUp)),
            Err(e) => {
                output.cut = Some(format!("it could not be written: {e}"));
                Err(Over::Unwritten)
            }
        },
        Err(mpsc::RecvTimeoutError::Timeout) if quits && x.io.host.reader_gone() => {
            Err(Over::ReaderGone)
        }
        Err(mpsc::RecvTimeoutError::Timeout) => Ok(false),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(Over::Ended),
    }
}

/// Carries `stream` until it ends; `tick` is told of what asks this run to end (when `watch` takes it over), of a new
/// terminal size and of time that goes by, and says whether to go on.
pub(crate) fn carry(
    x: &mut Run<'_, '_>,
    stream: LocalStream,
    how: How,
    watch: bool,
    tick: &mut dyn FnMut(Tick) -> Next,
) -> Carried {
    // Keys go to the container as they are typed; with no input of its own (`-t` alone) Ctrl-C stays this run's.
    let keys = how.tty && how.stdin;
    // Before the terminal is changed: from here on nothing ends this run without it being put right.
    let told = (watch || keys).then(|| x.io.host.signals());
    let seen = Arc::<Input>::default();
    let raw = (keys && x.io.term.stdin)
        .then(|| x.io.host.raw_terminal())
        .flatten();
    let (pressed, presses) = mpsc::channel();
    if how.stdin {
        let typed = keys && x.io.term.stdin;
        pump(
            x,
            &stream,
            (typed, raw.is_some()),
            (pressed, Arc::clone(&seen)),
        );
    }
    let mut after = how.answers.map(|a| match keys {
        true => After::Keys(WayOut::new(presses, a)),
        false => After::Beginning(Begins::new(a)),
    });
    let rx = coming(stream, how.stdin);
    let mut output = Output {
        tty: how.tty,
        first: Vec::new(),
        frames: Frames::default(),
        lines: x.mode.v2.then(Lines::default),
        since: how.since,
        losses: how.reads.then(Losses::default),
        cut: None,
    };
    let (mut size, quits) = (None, how.reads && !x.mode.quiet);
    let over = loop {
        let wrote = match turn(x, &rx, &mut output, quits) {
            Ok(wrote) => wrote,
            Err(over) => break over,
        };
        if after.as_mut().is_some_and(|a| !stays(x, a, wrote)) {
            break Over::Unanswered;
        }
        let came = told.as_ref().and_then(|came| came());
        if let Some(over) = heeds(x, came, keys, tick) {
            break over;
        }
        let left = seen.detached.load(Ordering::SeqCst);
        let gone = !left && seen.gone.load(Ordering::SeqCst);
        if how.tty && (gone || !resized(x, &mut size, tick)) {
            break Over::Told(Signal::HangUp);
        }
    };
    output.over(x, over == Over::Ended);
    let sent = || seen.cut.get().cloned().map(Cut::Input);
    Carried {
        came: told,
        detached: seen.detached.load(Ordering::SeqCst),
        cut: output.cut.map(Cut::Output).or_else(sent),
        missing: output.losses.is_some_and(|l| l.seen()),
        first: output.first,
        over,
    }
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

    /// What nobody takes is not read either, so the engine holds the program up and nothing piles up here.
    #[test]
    fn a_stream_that_nobody_writes_on_is_not_read_to_its_end() {
        let (mut theirs, ours) = std::os::unix::net::UnixStream::pair().unwrap();
        theirs.set_nonblocking(true).unwrap();
        let rx = coming(LocalStream::from(ours), false);
        let (mut taken, mut full) = (0, 0);
        while full < 20 && taken < 64 << 20 {
            match theirs.write(&[7; PIECE]) {
                Ok(n) => (taken, full) = (taken + n, 0),
                Err(_) => {
                    full += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        assert!(taken < 4 << 20, "{taken}");
        drop(rx);
    }

    /// Gives what it has, then fails with this.
    struct Breaks(Option<Vec<u8>>, io::ErrorKind);

    impl Read for Breaks {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let has = self.0.take().ok_or(self.1)?;
            buf[..has.len()].copy_from_slice(&has);
            Ok(has.len())
        }
    }

    #[test]
    fn a_stream_that_breaks_is_not_one_that_ends() {
        let comes = |why, fed| -> Vec<Result<Vec<u8>, io::ErrorKind>> {
            let rx = coming(Breaks(Some(b"half".to_vec()), why), fed);
            rx.iter().map(|p| p.map_err(|e| e.kind())).collect()
        };
        let (reset, half) = (io::ErrorKind::ConnectionReset, Ok(b"half".to_vec()));
        assert_eq!(comes(reset, false), [half.clone(), Err(reset)]);
        let other = io::ErrorKind::Other;
        assert_eq!(comes(other, true), [half.clone(), Err(other)]);
        // The engine closed it with some of the input unread.
        assert_eq!(comes(reset, true), [half]);
    }

    #[test]
    fn the_keys_that_leave_a_session_are_known_however_they_come() {
        let seen = |typed: &[&[u8]]| {
            let mut last = 0;
            typed.iter().any(|t| detaches(&mut last, t))
        };
        assert!(seen(&[b"ls\n\x10\x11"]) && seen(&[b"\x10", b"\x11"]));
        assert!(!seen(&[b"\x10x\x11"]) && !seen(&[b"\x11\x10"]));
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
