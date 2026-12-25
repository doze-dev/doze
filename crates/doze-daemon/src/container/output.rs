//! A container's output as its process passes it on: each line of this start once, none of an earlier one.
//!
//! The engine keeps a container's output over its runs as records (a line, or a piece of one too long), and can only be
//! asked for the newest so many of them and what follows. So it is asked for them with their times, and a [`Cursor`]
//! tells those that are new: later than the last one passed on, or, before there is one, no earlier than the start.
//!
//! | clock | stamps |
//! |---|---|
//! | the engine's (this machine's wall clock, not the VM's) | each record, as its first byte arrives |
//! | the same | `started_ms`, before the engine reads any output of that start |
//!
//! Records of one stream are therefore in the order of their times; stdout's and stderr's are not in each other's (a
//! line begun early may end late), so each stream has its own place. Records of one time are told apart by counting.
//! The clock may be set back: once the last record passed on is found, or as many as were asked for have come, all
//! that follows is new whatever its time says. A clock set back by more than the time since the last run can show lines of
//! that run again, or hold back up to as many lines as were asked for.

use std::ops::Range;

/// How many of the newest records are asked for at first: far more than are printed between a start and the asking,
/// far fewer than a long log holds.
pub(super) const FIRST: u64 = 256;
/// How many of a container that ran already when its process came to it.
const TAKEN_UP: u64 = 1024;
/// How much further back each next asking goes.
const FURTHER: u64 = 8;
/// The most further askings by number: the next one is for the whole log.
const MOST: u64 = 1 << 20;
/// The longest piece the engine keeps as one record.
const LONGEST: usize = 16 << 10;

/// A record's time as the engine writes it, `2026-12-25T08:41:07.123456789Z`: always so long and in UTC, so that times
/// are in the order of their letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Stamp([u8; Self::LEN]);

impl Stamp {
    const LEN: usize = 30;
    const SHAPE: &[u8; Self::LEN] = b"0000-00-00T00:00:00.000000000Z";

    /// The time and the space after it at the front of `b`, if it begins so.
    fn read(b: &[u8]) -> Option<Self> {
        let at: [u8; Self::LEN] = b.get(..Self::LEN)?.try_into().ok()?;
        let shaped = at.iter().zip(Self::SHAPE).all(|(b, s)| match s {
            b'0' => b.is_ascii_digit(),
            s => b == s,
        });
        (shaped && b.get(Self::LEN) == Some(&b' ')).then_some(Self(at))
    }

    /// The first moment of a millisecond since the Unix epoch.
    fn of_ms(ms: u64) -> Self {
        let said = doze_control::Timestamp::from_unix_nanos(i128::from(ms) * 1_000_000);
        let mut at = *Self::SHAPE;
        let digits = said.as_str().trim_end_matches('Z').bytes();
        for (to, from) in at.iter_mut().zip(digits) {
            *to = from;
        }
        Self(at)
    }
}

/// How far one stream was passed on: the time of its last record, and how many of that time were.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    at: Stamp,
    said: u64,
}

impl Place {
    fn is_before(&self, at: Stamp) -> bool {
        at > self.at || self.said == 0 && at == self.at
    }
}

/// What was passed on of a container's output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cursor {
    /// Stdout's and stderr's.
    places: [Place; 2],
    /// The stream of the last record passed on.
    last: Option<u8>,
    /// It ran already when this process came to it: what it printed is wanted, but not all of a long run.
    taken_up: bool,
}

/// Which of the two places is `stream`'s (2: stderr).
fn slot(stream: u8) -> usize {
    usize::from(stream == 2)
}

impl Cursor {
    /// Nothing passed on yet of the start at `started_ms`.
    pub(super) fn at_start(started_ms: u64, taken_up: bool) -> Self {
        let place = Place {
            at: Stamp::of_ms(started_ms),
            said: 0,
        };
        Self {
            places: [place, place],
            last: None,
            taken_up,
        }
    }

    fn place(&self, stream: u8) -> Place {
        let [out, err] = self.places;
        if slot(stream) == 0 { out } else { err }
    }

    /// A record was passed on.
    fn pass(&mut self, stream: u8, at: Stamp) {
        self.last = Some(stream);
        if let Some(p) = self.places.get_mut(slot(stream)) {
            p.said = if p.at == at { p.said + 1 } else { 1 };
            p.at = at;
        }
    }
}

/// What a record is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    /// Passed on before, or of an earlier start.
    Old,
    New,
    /// New, but others that are new may come before it, further back than was asked for.
    Cut,
}

/// One asking for the newest records, and what followed them.
#[derive(Debug, Clone)]
pub(super) struct Window {
    /// How many were asked for (`None`: the whole log).
    asked: Option<u64>,
    /// Nothing is further back: the last asking, for fewer, began with the same record; or no more is wanted.
    whole: bool,
    /// What the last asking began with, and this one.
    before: Option<(u8, Stamp, usize)>,
    first: Option<(u8, Stamp, usize)>,
    read: u64,
    /// How many were of the time and stream of the last record passed on.
    met: u64,
    /// All that comes from here on is new.
    open: bool,
}

impl Window {
    /// The first asking.
    pub(super) fn new(cursor: &Cursor) -> Self {
        let bounded = cursor.taken_up && cursor.last.is_none();
        Self::asking(Some(if bounded { TAKEN_UP } else { FIRST }), bounded, None)
    }

    fn asking(asked: Option<u64>, whole: bool, before: Option<(u8, Stamp, usize)>) -> Self {
        Self {
            asked,
            whole: whole || asked.is_none(),
            before,
            first: None,
            read: 0,
            met: 0,
            open: false,
        }
    }

    /// The next asking, further back.
    pub(super) fn further(&self) -> Self {
        let asked = self.asked.filter(|n| *n < MOST).map(|n| n * FURTHER);
        Self::asking(asked, false, self.first)
    }

    /// How many records to ask for.
    pub(super) fn asked(&self) -> Option<u64> {
        self.asked
    }

    fn judge(&mut self, cursor: &Cursor, stream: u8, at: Option<Stamp>, len: usize) -> Is {
        if self.open {
            return Is::New;
        }
        self.read += 1;
        let full = self.asked == Some(self.read);
        let is = match at {
            Some(at) => self.place(cursor, stream, at, len),
            None => Is::Old,
        };
        if is == Is::Old && full && !self.open {
            // The rest is printed from now on; but the last record passed on should have been among these.
            if cursor.last.is_some() && !self.whole {
                return Is::Cut;
            }
            self.open = true;
        }
        is
    }

    /// As [`Window::judge`], by the time of a record.
    fn place(&mut self, cursor: &Cursor, stream: u8, at: Stamp, len: usize) -> Is {
        if self.read == 1 {
            self.first = Some((stream, at, len));
            self.whole |= self.first == self.before;
        }
        let place = cursor.place(stream);
        if place.is_before(at) {
            // Before anything was passed on, one older record shows that the start is within what was asked for.
            let reaches = cursor.last.is_none() && self.read > 1;
            self.open = reaches || self.whole;
            return if self.open { Is::New } else { Is::Cut };
        }
        if at == place.at && cursor.last.is_some_and(|l| slot(l) == slot(stream)) {
            self.met += 1;
            self.open = self.met == place.said;
        }
        Is::Old
    }
}

/// New output, in the order it came: which stream, and its bytes.
pub(super) type Piece = (u8, Vec<u8>);

/// What came of some bytes of a stream.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Took {
    All,
    /// The asking did not reach back far enough: nothing of it after the pieces given was passed on.
    Cut,
}

/// The bytes of one answer, cut back into the engine's records.
pub(super) struct Reader {
    /// In Docker's frames (a byte for which stream, three zeros, a big-endian length); a terminal's output has none.
    framed: bool,
    held: Vec<u8>,
}

impl Reader {
    pub(super) fn new(framed: bool) -> Self {
        Self {
            framed,
            held: Vec::new(),
        }
    }

    /// Whether every record begun was taken: a stream that broke may have ended within one.
    pub(super) fn is_whole(&self) -> bool {
        self.held.is_empty()
    }

    /// Takes `got`, and adds what is new to `out`. `ended`: the container has ended and no more comes, so a terminal's
    /// last line may lack its newline.
    pub(super) fn take(
        &mut self,
        got: &[u8],
        ended: bool,
        (cursor, window): (&mut Cursor, &mut Window),
        out: &mut Vec<Piece>,
    ) -> Took {
        self.held.extend_from_slice(got);
        let mut used = 0;
        let mut took = Took::All;
        while let Some(r) = self.next(used, ended, cursor) {
            let text = self.held.get(r.text).unwrap_or_default();
            match window.judge(cursor, r.stream, r.at, text.len()) {
                Is::Old => {}
                Is::New => {
                    if let Some(at) = r.at {
                        cursor.pass(r.stream, at);
                    }
                    match out.last_mut() {
                        Some((s, so_far)) if *s == r.stream => so_far.extend_from_slice(text),
                        _ => out.push((r.stream, text.to_vec())),
                    }
                }
                Is::Cut => {
                    took = Took::Cut;
                    break;
                }
            }
            used = r.end;
        }
        self.held.drain(..used);
        took
    }

    /// The record that begins at `from`, once all of it is held.
    fn next(&self, from: usize, ended: bool, cursor: &Cursor) -> Option<Record> {
        let b = self.held.get(from..).filter(|b| !b.is_empty())?;
        if self.framed {
            let (stream, body, used) = frame(b)?;
            let at = Stamp::read(body);
            let end = from + used;
            let text = end - body.len() + at.map_or(0, |_| Stamp::LEN + 1)..end;
            return Some(Record {
                stream,
                at,
                text,
                end,
            });
        }
        let at = Stamp::read(b);
        let begins = at.map_or(0, |_| Stamp::LEN + 1);
        let mut len = raw_len(b.get(begins..)?, ended)?;
        if at.is_some_and(|at| cursor.last.is_none() && !cursor.place(1).is_before(at)) {
            // What an earlier run left without a newline has this start's first record right behind it. A time in a
            // line of this start is the container's own to print, by the VM's clock.
            let old = b.get(begins..begins + len)?;
            let next = |i: &usize| {
                old.get(*i..)
                    .and_then(Stamp::read)
                    .is_some_and(|n| n >= cursor.place(1).at)
            };
            len = (1..len).find(next).unwrap_or(len);
        }
        let end = from + begins + len;
        Some(Record {
            stream: 1,
            at,
            text: from + begins..end,
            end,
        })
    }
}

/// One record in the bytes held: its text there, and where the next begins.
struct Record {
    stream: u8,
    at: Option<Stamp>,
    text: Range<usize>,
    end: usize,
}

/// How long the first record of a terminal's output is, its time aside: to its newline, or as long as one may be.
fn raw_len(b: &[u8], ended: bool) -> Option<usize> {
    let most = b.get(..LONGEST).unwrap_or(b);
    match most.iter().position(|c| *c == b'\n') {
        Some(i) => Some(i + 1),
        None if most.len() == LONGEST || ended => Some(most.len()),
        None => None,
    }
}

/// The first whole frame of `b`: its stream, its body, and how many bytes it took.
fn frame(b: &[u8]) -> Option<(u8, &[u8], usize)> {
    let head = b.get(..8)?;
    let len = u32::from_be_bytes([*head.get(4)?, *head.get(5)?, *head.get(6)?, *head.get(7)?]);
    let end = 8usize.checked_add(usize::try_from(len).ok()?)?;
    Some((*head.first()?, b.get(8..end)?, end))
}
