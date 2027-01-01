//! Docker's frames, taken apart as they come: a byte for what it is, three zeros, a big-endian length. Kinds 0 and 1 are
//! standard output, 2 is standard error. Kind 3 is the engine's own error: the stream broke, and this is why. To a client of
//! doze's protocol it says the same as standard error, in a last frame ([`engines_word`]): it is passed on at once like any
//! other, and counts when nothing comes after it. A kind that nobody knows here is neither output nor an end.
//!
//! What is no frame at the start (an engine's sentence in place of a process) is passed on whole, as standard error.

use super::engines_word;

#[derive(Clone, Default)]
pub(super) struct Frames {
    held: Vec<u8>,
    /// There was a frame, so what is none now is no sentence either.
    begun: bool,
    raw: bool,
    /// Why the stream broke, if the last frame is the engine's word for that.
    last: Option<String>,
    /// The same, known for sure.
    broke: Option<String>,
}

impl Frames {
    pub(super) fn feed(&mut self, bytes: &[u8], each: &mut impl FnMut(u8, &[u8])) {
        if self.raw {
            each(2, bytes);
            return;
        }
        self.held.extend_from_slice(bytes);
        loop {
            if self.held.iter().skip(1).take(3).any(|b| *b != 0) {
                let text = std::mem::take(&mut self.held);
                if self.begun {
                    let why = || "the engine sent what is no output".to_owned();
                    self.broke.get_or_insert_with(why);
                }
                self.raw = true;
                each(2, &text);
                return;
            }
            let Some(&[kind, _, _, _, a, b, c, d]) = self.held.first_chunk::<8>() else {
                return;
            };
            let len = usize::try_from(u32::from_be_bytes([a, b, c, d])).unwrap_or(usize::MAX);
            let end = len.saturating_add(8);
            let Some(body) = self.held.get(8..end) else {
                return;
            };
            self.begun = true;
            match kind {
                0..=2 => {
                    self.last = (kind == 2).then(|| engines_word::piece(body)).flatten();
                    each(kind, body);
                }
                3 => {
                    let said = String::from_utf8_lossy(body);
                    let said = said.trim();
                    let why = said.strip_prefix("doze-containers: ").unwrap_or(said);
                    self.broke.get_or_insert_with(|| why.to_owned());
                }
                _ => {}
            }
            self.held.drain(..end);
        }
    }

    /// Why the stream broke, as the engine said it, now that no more comes. In a `log` its words on standard error are of an
    /// earlier break: it says nothing there of the stream that carries the log.
    pub(super) fn broke(&mut self, log: bool) -> Option<String> {
        let last = self.last.take().filter(|_| !log);
        self.broke.take().or(last)
    }

    /// The beginning of a piece whose rest never came; whether there was one.
    pub(super) fn rest(&mut self, each: &mut impl FnMut(u8, &[u8])) -> bool {
        let held = std::mem::take(&mut self.held);
        match held.split_first() {
            None => return false,
            // A sentence too short to be told from a frame.
            Some((3.., _)) if !self.begun && held.len() < 4 => {
                each(2, &held);
                return false;
            }
            Some((kind @ 0..=2, _)) => each(*kind, held.get(8..).unwrap_or_default()),
            Some(_) => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(kind: u8, body: &str) -> Vec<u8> {
        let len = u32::try_from(body.len()).unwrap_or(0).to_be_bytes();
        [&[kind, 0, 0, 0][..], &len, body.as_bytes()].concat()
    }

    /// What is passed on of `sent`, however it is cut, and why it broke.
    fn told(sent: &[Vec<u8>]) -> (Vec<(u8, String)>, Option<String>) {
        let all = sent.concat();
        let by = |size: usize| {
            let (mut f, mut got) = (Frames::default(), Vec::<(u8, String)>::new());
            let mut each = |w, b: &[u8]| got.push((w, String::from_utf8_lossy(b).into_owned()));
            for piece in all.chunks(size) {
                f.feed(piece, &mut each);
            }
            assert!(!f.rest(&mut each));
            assert_eq!(f.broke, f.clone().broke(true), "a log has no last word");
            (got, f.broke(false))
        };
        assert_eq!(by(3), by(all.len()));
        by(all.len())
    }

    const BROKE: &str =
        "the connection to the program broke, and the rest of its output is missing here";
    const LOST: &str = "\r\ndoze-containers: a panic\r\ndoze: perhaps the last bytes of output are missing here.\r\n";

    #[test]
    fn a_stream_that_the_engine_says_broke_is_broken_off_and_its_words_are_shown() {
        let a = || frame(1, "a\n");
        let first = (1, "a\n".to_owned());
        for said in ["doze-containers: no more", "no more"] {
            let got = told(&[a(), frame(3, said)]);
            assert_eq!(got, (vec![first.clone()], Some("no more".to_owned())));
        }
        let fixed = format!("doze-containers: {BROKE}\n");
        for (said, why) in [(fixed.as_str(), BROKE), (LOST, "a panic")] {
            let shown = vec![first.clone(), (2, said.to_owned())];
            assert_eq!(told(&[a(), frame(2, said)]), (shown, Some(why.to_owned())));
            // Not the last, or not on standard error.
            assert_eq!(told(&[frame(2, said), a()]).1, None);
            assert_eq!(told(&[frame(1, said)]).1, None);
        }
        // What is no frame, after frames.
        let (mut f, mut got) = (Frames::default(), Vec::new());
        let sent = [a(), b"what".to_vec()].concat();
        f.feed(&sent, &mut |which, b| got.push((which, b.to_vec())));
        assert_eq!(got, [(1, b"a\n".to_vec()), (2, b"what".to_vec())]);
        assert!(f.broke(false).is_some());
    }

    /// Byte for byte, and as soon as it comes: `logs -f` of a program that says such a line and then nothing for an hour.
    #[test]
    fn what_a_program_writes_is_its_own_and_is_not_held_back() {
        for own in [
            "doze-containers: listening on /run/x\n",
            "doze-containers: cannot start\n  because: the disk is full\n  fix: make room\n",
            "doze-containers: ",
            "\r\ndoze-containers: no end",
        ] {
            let (mut f, mut got) = (Frames::default(), Vec::new());
            f.feed(&frame(2, own), &mut |which, b| {
                got.push((which, b.to_vec()))
            });
            assert_eq!(got, [(2, own.as_bytes().to_vec())]);
            assert_eq!(f.broke(false), None, "{own:?}");
        }
    }

    #[test]
    fn a_kind_that_nobody_knows_is_neither_output_nor_an_end() {
        let (got, broke) = told(&[
            frame(7, "new"),
            frame(1, "a"),
            frame(200, "x"),
            frame(1, "b"),
        ]);
        assert_eq!((got, broke), (vec![(1, "a".into()), (1, "b".into())], None));
    }
}
