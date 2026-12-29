//! Whether the engine says in a log that some of it is missing: a line of its own where the output was
//! ([`verbs::MISSING_HERE`]), which a script that reads the log would take for the program's.

use doze_containers_view::verbs;

/// How much of a line is kept until the rest of it comes: the sentence is at its beginning.
const LINE: usize = 256;

#[derive(Debug, Default)]
pub(super) struct Losses {
    seen: bool,
    /// The line that has begun, for output that comes in any pieces.
    line: Vec<u8>,
}

/// Whether `line` is the engine's sentence, with a time before it or without.
fn says_so(line: &[u8]) -> bool {
    let line = line.get(..LINE).unwrap_or(line);
    let line = String::from_utf8_lossy(line);
    let (begins, has) = verbs::MISSING_HERE;
    let is = |l: &str| l.starts_with(begins) && l.contains(has);
    let stamped = line.split_once(' ').filter(|(at, _)| at.ends_with('Z'));
    is(&line) || stamped.is_some_and(|(_, said)| is(said))
}

impl Losses {
    pub(super) fn seen(&self) -> bool {
        self.seen
    }

    /// A line, or one piece of a long one.
    pub(super) fn piece(&mut self, piece: &[u8]) {
        self.seen = self.seen || says_so(piece);
    }

    /// Output cut anywhere.
    pub(super) fn feed(&mut self, bytes: &[u8]) {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            let room = LINE.saturating_sub(self.line.len()).min(part.len());
            self.line
                .extend_from_slice(part.get(..room).unwrap_or_default());
            if part.ends_with(b"\n") {
                self.seen = self.seen || says_so(&self.line);
                self.line.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_sentence_is_known_however_it_comes() {
        let said = "doze: 500 bytes of output are missing here. They were printed while no engine ran.\r\n";
        for line in [
            said.to_owned(),
            format!("2026-12-29T10:00:00.123456789Z {said}"),
        ] {
            let mut l = Losses::default();
            l.piece(line.as_bytes());
            assert!(l.seen(), "{line}");
            let mut l = Losses::default();
            for piece in format!("a program's\r\n{line}more").as_bytes().chunks(7) {
                l.feed(piece);
            }
            assert!(l.seen(), "{line}");
        }
        let mut l = Losses::default();
        l.piece(b"doze: perhaps the last bytes of output are missing here.\r\n");
        assert!(l.seen());
        let mut l = Losses::default();
        l.piece(b"doze: all is well\n");
        l.feed(b"it said: 5 bytes of output are missing here. \ndoze: nothing\n");
        assert!(!l.seen());
    }
}
