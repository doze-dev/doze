//! One container's log: what is kept of it, where the person is in it, and its keys. The
//! bytes of the stream become lines in [`Feed`]; both are pure.

use crate::model::{Filter, Model};
use crate::msg::{Cmd, Key};
use crate::screens::Screen;
use doze_containers_client::control::ContainerPhase;
use doze_containers_view::logs as words;
use ratatui_core::layout::Rect;
use std::collections::{HashSet, VecDeque};

/// The id the engine's own log is read under: no container has it.
pub(crate) const ENGINE: &str = "";

/// The log screen's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logs {
    /// The container's id.
    pub id: String,
    /// The lines kept, oldest first (at most [`words::KEPT`], and `HELD` more while it is paused).
    pub lines: VecDeque<String>,
    /// What they weigh together, in bytes.
    weight: usize,
    /// New lines are followed: the end stays in sight.
    pub following: bool,
    /// The stream is open (the engine ends it when the container sleeps or exits).
    pub open: bool,
    /// Long lines are wrapped instead of cut.
    pub wrapped: bool,
    /// How many lines above the end the window stands.
    pub up: usize,
    /// The search (`/`): only lines with its text are shown.
    pub search: Filter,
    /// The match stepped to (`n`, `N`), among the lines kept.
    pub(crate) mark: Option<usize>,
    /// What a key did (a file saved), until the next key.
    pub said: Option<String>,
    /// How many lines came since it was paused.
    pub(crate) came: usize,
    /// How many of those are not kept: there is no more room under what is being read.
    pub(crate) missed: usize,
    /// How many lines came too fast to be drawn and were let go before they got here.
    pub(crate) skipped: usize,
    /// Its container ran again while it was paused: what it wrote since is read when it is followed again.
    pub(crate) behind: bool,
    /// The log is about to be read again from its kept end: what comes next takes the place of what is here.
    replaced: bool,
}

/// How many lines more than [`words::KEPT`] a paused log holds. Nothing of what is being read is dropped for them:
/// when they are full, what comes is counted and not kept, and read again when the log is followed.
const HELD: usize = words::KEPT;
/// The most that the lines kept weigh together, in bytes, and as much again while the log is paused: a few very long
/// lines are as bad as many.
pub(crate) const WEIGHT: usize = 8 << 20;

impl Logs {
    /// The log of container `id`, about to be read.
    #[must_use]
    pub fn new(id: &str) -> Logs {
        Logs {
            id: id.to_owned(),
            lines: VecDeque::new(),
            weight: 0,
            following: true,
            open: true,
            wrapped: false,
            up: 0,
            search: Filter::default(),
            mark: None,
            said: None,
            came: 0,
            missed: 0,
            skipped: 0,
            behind: false,
            replaced: false,
        }
    }

    /// How many lines more are kept under what the person reads: none takes the place of one there, and none after one
    /// that was not kept, which would stand where that one belongs.
    fn room(&self) -> usize {
        match self.missed {
            0 if self.weight < 2 * WEIGHT => (words::KEPT + HELD).saturating_sub(self.lines.len()),
            _ => 0,
        }
    }

    /// `n` lines were let go before they got here. Of a log that is followed they are older than all that is kept of
    /// it, in one that is paused they are missing under what is read.
    pub(crate) fn skip(&mut self, n: usize) {
        // They belong to the reading that begins, not to the one whose lines stand here.
        if n > 0 && std::mem::take(&mut self.replaced) {
            self.forget();
        }
        if self.following {
            self.skipped += n;
        } else {
            self.came += n;
            self.missed += n;
        }
    }

    /// Drops the oldest lines over what is kept of a log that is followed.
    fn trim(&mut self) {
        while self.following && (self.lines.len() > words::KEPT || self.weight > WEIGHT) {
            let Some(gone) = self.lines.pop_front() else {
                break;
            };
            self.weight -= gone.len();
            self.mark = self.mark.map(|at| at.saturating_sub(1));
        }
    }

    /// Followed again after a pause. Whether it has to be read again from its kept end, because not all that came is
    /// here.
    fn resume(&mut self) -> bool {
        let came = std::mem::take(&mut self.came);
        if came > words::KEPT {
            self.said = Some(words::caught_up(came));
        }
        self.trim();
        let again = self.missed > 0 || self.behind;
        self.missed = 0;
        self.behind = false;
        again
    }

    /// The log is read again from its kept end: the first lines of that take the place of these.
    pub(crate) fn read_again(&mut self) {
        self.replaced = true;
        self.open = true;
    }

    /// The lines the search matches, by where they stand among those kept.
    #[must_use]
    pub(crate) fn matches(&self) -> Vec<usize> {
        let want = self.search.text.to_lowercase();
        if want.is_empty() {
            return Vec::new();
        }
        let lines = self.lines.iter().enumerate();
        lines
            .filter(|(_, l)| self.text(l).to_lowercase().contains(&want))
            .map(|(n, _)| n)
            .collect()
    }

    /// `n` and `N`: the match before the one shown (the newest, at first) or after it, among all the lines around
    /// it, in a window of `room`.
    fn step(&mut self, older: bool, room: usize) {
        let found = self.matches();
        let to = match self.mark {
            Some(at) if older => found.iter().rev().find(|n| **n < at),
            Some(at) => found.iter().find(|n| **n > at),
            None => found.last(),
        };
        let Some(to) = to.copied() else {
            let way = if older { "older" } else { "newer" };
            self.said = Some(match found.len() {
                0 => "nothing matches".to_owned(),
                _ => format!("no {way} match"),
            });
            return;
        };
        self.mark = Some(to);
        self.following = false;
        // The match in the middle of the window; a wrapped line takes rows of its own, so then at its foot.
        let under = if self.wrapped { 0 } else { room / 2 };
        let window = if self.wrapped { 1 } else { room.max(1) };
        let below = self.lines.len().saturating_sub(to + 1);
        self.up = below
            .saturating_sub(under)
            .min(self.lines.len().saturating_sub(window));
    }

    /// The lines on screen: with a search and no match stepped to, only the matches.
    #[must_use]
    pub(crate) fn shown(&self) -> Vec<&str> {
        if self.mark.is_some() {
            return self.lines.iter().map(String::as_str).collect();
        }
        self.found()
    }

    /// The lines the search leaves (all of them without one), as kept: with the time the engine put in front of
    /// each, which the search does not look in.
    #[must_use]
    pub fn found(&self) -> Vec<&str> {
        let want = self.search.text.to_lowercase();
        self.lines
            .iter()
            .map(String::as_str)
            .filter(|l| want.is_empty() || self.text(l).to_lowercase().contains(&want))
            .collect()
    }

    /// A kept line without the time the engine put in front of a container's (the engine's own log is as written).
    fn text<'a>(&self, line: &'a str) -> &'a str {
        if self.id == ENGINE {
            line
        } else {
            words::stamped(line, None).1
        }
    }

    /// New lines from the stream. While the person reads further up, the window stays on what they read.
    pub fn add(&mut self, mut lines: Vec<String>) {
        if std::mem::take(&mut self.replaced) {
            self.forget();
        }
        if !self.following {
            let room = self.room();
            self.came += lines.len();
            self.missed += lines.len().saturating_sub(room);
            lines.truncate(room);
        }
        let want = self.search.text.to_lowercase();
        // Where only matches are shown, only they move what is read.
        let all = want.is_empty() || self.mark.is_some();
        let added = lines
            .iter()
            .filter(|l| all || self.text(l).to_lowercase().contains(&want))
            .count();
        self.weight += lines.iter().map(String::len).sum::<usize>();
        self.lines.extend(lines);
        self.trim();
        if !self.following {
            self.up = (self.up + added).min(self.lines.len().saturating_sub(1));
        }
    }

    /// Moves `by` lines up, in a window of `room`: no further than the first line at its top, and back at the end it
    /// follows again.
    fn scroll(&mut self, by: isize, room: usize) {
        // Wrapped lines take more rows than one, so the first may stand anywhere in the window.
        let window = if self.wrapped { 1 } else { room.max(1) };
        let top = self.shown().len().saturating_sub(window);
        self.up = self.up.saturating_add_signed(by).min(top);
        if by > 0 && self.up > 0 {
            self.following = false;
        } else if by < 0 && self.up == 0 {
            self.following = true;
        }
    }
}

/// The container whose log is open was removed, and one of its name is there, `new`: its log is read from here on. What
/// a person reads further up stays until they follow again.
pub(crate) fn made_anew(m: &mut Model, new: String, cmds: &mut Vec<Cmd>) {
    let ask = read(m, &new);
    let Some(logs) = &mut m.logs else { return };
    logs.id = new;
    logs.said = Some(words::made_anew(logs.following).to_owned());
    if logs.following {
        // Its first lines take the place of the old one's, which stand here until then.
        logs.open = true;
        cmds.push(ask);
    } else {
        logs.behind = true;
    }
}

/// The command that reads `id`'s log; a container without a terminal of its own frames its output.
pub(crate) fn read(m: &Model, id: &str) -> Cmd {
    let framed = m
        .containers
        .iter()
        .find(|c| c.id == id)
        .is_none_or(|c| !c.request.tty);
    Cmd::Logs {
        id: id.to_owned(),
        framed,
    }
}

/// On a container's details: when it failed, its last lines are read once for why it stopped ([`Cmd::Why`]).
pub(crate) fn why(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(c) = m.detailed() else { return };
    let notices = &m.notices;
    if !doze_containers_view::why::failed(c, notices) {
        return;
    }
    let id = c.id.clone();
    if let Cmd::Logs { framed, .. } = read(m, &id) {
        m.why = None;
        cmds.push(Cmd::Why { id, framed });
    }
}

/// The container on the details screen ended again, or the engine says something new of it: why is read once more.
/// What was read before stays on screen until then.
pub(crate) fn why_again(m: &mut Model, id: &str, cmds: &mut Vec<Cmd>) {
    if !m.detailed().is_some_and(|c| c.id == id) {
        return;
    }
    let before = m.why.take();
    why(m, cmds);
    m.why = before.filter(|(read, _)| read == id);
}

/// The selected container's last lines, for the panel beside the list: read when the selection, its state or its
/// wakes change, and every ten seconds while it runs. Reading wakes nothing.
pub(crate) fn beside(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let beside = m
        .size
        .is_some_and(|(w, h)| crate::draw_home::fits(Rect::new(0, 0, w, h)));
    if !beside || m.screen != Screen::Containers || m.logs.is_some() {
        return;
    }
    let Some(c) = m.selected() else { return };
    let turn = match c.phase {
        ContainerPhase::Running => m.now_ms / 10_000,
        _ => 0,
    };
    let key = (c.id.clone(), c.phase, u64::from(c.wakes), turn);
    if m.tailed.as_ref() == Some(&key) {
        return;
    }
    let id = key.0.clone();
    if let Cmd::Logs { framed, .. } = read(m, &id) {
        m.tailed = Some(key);
        cmds.push(Cmd::Why { id, framed });
    }
}

/// What a key did to a log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Took {
    /// It changed what is shown of the log, or was typed into its search.
    Done,
    /// It asks to leave the log.
    Leave,
    /// It asks for the lines kept to be saved to a file.
    Save,
    /// It is followed again, and has to be read again from its kept end.
    Again,
    /// It is no key of a log.
    Nothing,
}

impl Logs {
    /// A key on a log shown in `room` rows: the search, the matches, following, wrapping and moving.
    pub(crate) fn key(&mut self, key: Key, room: usize) -> Took {
        let paused = !self.following;
        let took = self.press(key, room);
        if paused && self.following && self.resume() {
            return Took::Again;
        }
        took
    }

    fn press(&mut self, key: Key, room: usize) -> Took {
        let page = isize::try_from(room).unwrap_or(1);
        self.said = None;
        if self.search.typing {
            match key {
                Key::Char(c) => self.search.text.push(c),
                Key::Backspace => {
                    self.search.text.pop();
                }
                Key::Enter => self.search.typing = false,
                Key::Esc => self.search = Filter::default(),
                _ => {}
            }
            self.mark = None;
            self.up = 0;
            return Took::Done;
        }
        match key {
            Key::Char('q') => return Took::Leave,
            // From a match in its place, back to the matches alone.
            Key::Esc if self.mark.is_some() => {
                self.mark = None;
                self.up = 0;
            }
            Key::Esc if !self.search.text.is_empty() => {
                self.search = Filter::default();
                self.up = 0;
            }
            Key::Esc => return Took::Leave,
            Key::Char('/') => self.search.typing = true,
            Key::Char('n') if !self.search.text.is_empty() => self.step(true, room),
            Key::Char('N') if !self.search.text.is_empty() => self.step(false, room),
            Key::Char('f') => {
                self.following = !self.following;
                if self.following {
                    self.up = 0;
                }
            }
            Key::Char('w') => self.wrapped = !self.wrapped,
            Key::Char('s') => return Took::Save,
            Key::Char('g') | Key::Home => self.scroll(isize::MAX, room),
            Key::Char('G') | Key::End => {
                self.up = 0;
                self.following = true;
            }
            Key::Up | Key::Char('k') => self.scroll(1, room),
            Key::Down | Key::Char('j') => self.scroll(-1, room),
            Key::PageUp => self.scroll(page, room),
            Key::PageDown => self.scroll(-page, room),
            _ => return Took::Nothing,
        }
        Took::Done
    }

    /// Drops every line kept, and with them the place in them: they are about to be read again.
    pub(crate) fn forget(&mut self) {
        self.lines.clear();
        self.weight = 0;
        self.mark = None;
        self.up = 0;
        self.came = 0;
        self.missed = 0;
        self.skipped = 0;
    }

    /// Where a line of the time `stamp` belongs: behind all that are as old. A line without a time goes to the end: it
    /// came now.
    fn place(&self, stamp: Option<&str>) -> usize {
        let last = self.lines.back().and_then(|l| words::stamp(l));
        match stamp {
            Some(stamp) if last.is_some_and(|last| last > stamp) => self
                .lines
                .partition_point(|kept| words::stamp(kept).is_none_or(|k| k <= stamp)),
            _ => self.lines.len(),
        }
    }

    /// The kept lines that are as young as the oldest of `lines` or younger: what of `lines` is there already is one of
    /// them. Many lines have one time, which a program that writes a lot gets for each piece of it.
    fn not_older(&self, lines: &[String]) -> HashSet<String> {
        let Some(oldest) = lines.iter().filter_map(|l| words::stamp(l)).min() else {
            return HashSet::new();
        };
        let kept = self.lines.iter().rev();
        kept.take_while(|l| words::stamp(l).is_none_or(|s| s >= oldest))
            .filter(|l| words::stamp(l).is_some())
            .cloned()
            .collect()
    }

    /// Lines of one member of a group, into the log of all of them: each where its time puts it, with `service` in
    /// front in a column `width` wide. A line that is there already (a stream read again from its kept end) is
    /// not kept twice, and one older than everything a full log keeps is left out.
    pub(crate) fn merge(&mut self, service: &str, width: usize, lines: Vec<String>) {
        let want = self.search.text.to_lowercase();
        let all = want.is_empty() || self.mark.is_some();
        let there = self.not_older(&lines);
        for raw in lines {
            let stamp = words::stamp(&raw);
            let text = stamp.map_or(raw.as_str(), |s| raw.get(s.len() + 1..).unwrap_or_default());
            let line = doze_containers_view::top::stack::merged(stamp, service, width, text);
            if there.contains(&line) {
                continue;
            }
            let at = self.place(stamp);
            if at == 0 && self.lines.len() >= words::KEPT {
                continue;
            }
            if !self.following && self.room() == 0 {
                self.came += 1;
                self.missed += 1;
                continue;
            }
            self.came += usize::from(!self.following);
            let below = self.lines.len() - at;
            let counts = all || self.text(&line).to_lowercase().contains(&want);
            self.weight += line.len();
            self.lines.insert(at, line);
            self.mark = self.mark.map(|m| if at <= m { m + 1 } else { m });
            // While the person reads further up, a line that lands under what they read does not move it.
            if !self.following && counts && below < self.up.max(1) {
                self.up = (self.up + 1).min(self.lines.len().saturating_sub(1));
            }
            self.trim();
        }
    }
}

/// A key on the log screen.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let room = m
        .size
        .map_or(1, |(_, h)| usize::from(h.saturating_sub(2)).max(1));
    let Some(logs) = &mut m.logs else { return };
    match logs.key(key, room) {
        Took::Leave => {
            m.logs = None;
            cmds.push(Cmd::LogsStop);
        }
        Took::Save => {
            let name = m.known.containers.iter().find(|c| c.id == logs.id);
            let of = if logs.id == ENGINE {
                "engine"
            } else {
                logs.id.as_str()
            };
            cmds.push(Cmd::SaveLog {
                file: words::file_name(name.map_or(of, |c| c.name.as_str())),
                lines: logs.lines.iter().cloned().collect(),
            });
        }
        Took::Again => {
            let id = logs.id.clone();
            cmds.push(if id == ENGINE {
                Cmd::EngineLog
            } else {
                read(m, &id)
            });
        }
        Took::Nothing if key == Key::Char('?') => m.sheet = Some(0),
        Took::Done | Took::Nothing => {}
    }
}

/// Turns the bytes of a log stream into lines safe to draw. A container without a terminal sends Docker's frames
/// (a header of eight bytes: the stream, three zeros, the length); one with a terminal sends its bytes as they
/// are. Bytes that are not a frame where one should begin are taken as they are from there on, so nothing is lost
/// to a guess.
#[derive(Debug, Default)]
pub struct Feed {
    framed: bool,
    /// The bytes of a frame's header that is not complete yet.
    held: Vec<u8>,
    /// How much of the frame begun is still to come: it is never waited for whole, for nobody knows how long it is.
    left: usize,
    /// The line being written.
    line: Vec<u8>,
}

/// The most one line keeps (the engine cuts its records at 16 KiB).
const LINE_MAX: usize = 32 << 10;

impl Feed {
    /// A feed for a stream that is `framed` or not.
    #[must_use]
    pub fn new(framed: bool) -> Feed {
        Feed {
            framed,
            ..Feed::default()
        }
    }

    fn text(&mut self, bytes: &[u8], out: &mut Vec<String>) {
        for &b in bytes {
            if b == b'\n' {
                out.push(words::clean(&String::from_utf8_lossy(&self.line)));
                self.line.clear();
            } else if self.line.len() < LINE_MAX {
                // A progress line is written over itself for as long as it takes: only its last is kept.
                if b == b'\r' && self.line.len() > LINE_MAX / 2 {
                    let now = words::clean(&String::from_utf8_lossy(&self.line));
                    self.line = now.into_bytes();
                }
                self.line.push(b);
            }
        }
    }

    /// The line left without a line feed when the stream ends: a program that dies often leaves one.
    pub fn rest(&mut self) -> Option<String> {
        let line = std::mem::take(&mut self.line);
        (!line.is_empty()).then(|| words::clean(&String::from_utf8_lossy(&line)))
    }

    /// Takes the next bytes of the stream and gives the lines they complete.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let (mut bytes, mut out) = (bytes, Vec::new());
        while !bytes.is_empty() {
            if !self.framed {
                self.text(bytes, &mut out);
                break;
            }
            let most = if self.left > 0 {
                self.left
            } else {
                8 - self.held.len()
            };
            let (now, rest) = bytes.split_at(most.min(bytes.len()));
            bytes = rest;
            if self.left > 0 {
                self.left -= now.len();
                self.text(now, &mut out);
                continue;
            }
            self.held.extend_from_slice(now);
            match *self.held {
                [0..=2, 0, 0, 0, a, b, c, d] => {
                    let len = u32::from_be_bytes([a, b, c, d]);
                    self.left = usize::try_from(len).unwrap_or(usize::MAX);
                    self.held.clear();
                }
                [_, _, _, _, _, _, _, _] => {
                    self.framed = false;
                    let held = std::mem::take(&mut self.held);
                    self.text(&held, &mut out);
                }
                _ => {}
            }
        }
        out
    }
}
