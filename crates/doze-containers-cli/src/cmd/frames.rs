//! Docker's frames, taken apart as they come: a byte for what it is, three zeros, a big-endian length. Kinds 0 and 1 are
//! standard output, 2 is standard error. Kind 3 is the engine's own error: the stream broke, and this is why. To a client of
//! doze's protocol it says the same as standard error, in a last frame whose line begins with [`verbs::ENGINE_SAYS`]. A kind
//! that nobody knows here is neither output nor an end.
//!
//! What is no frame at the start (an engine's sentence in place of a process) is passed on whole, as standard error.

use doze_containers_view::verbs::ENGINE_SAYS;

#[derive(Default)]
pub(super) struct Frames {
    held: Vec<u8>,
    /// There was a frame, so what is none now is no sentence either.
    begun: bool,
    raw: bool,
    /// What the engine may have said in the program's place: known once nothing comes after it.
    perhaps: Option<Vec<u8>>,
    broke: Option<String>,
}

/// Why the stream broke, if `said` is the engine saying that.
pub(super) fn why(said: &[u8]) -> Option<String> {
    let said = String::from_utf8_lossy(said);
    let line = said.trim_start().strip_prefix(ENGINE_SAYS)?;
    Some(line.lines().next().unwrap_or_default().trim().to_owned())
}

impl Frames {
    pub(super) fn feed(&mut self, bytes: &[u8], each: &mut impl FnMut(u8, &[u8])) {
        if self.raw {
            each(2, bytes);
            return;
        }
        if self.broke.is_some() {
            return;
        }
        self.held.extend_from_slice(bytes);
        loop {
            if self.held.iter().skip(1).take(3).any(|b| *b != 0) {
                let text = std::mem::take(&mut self.held);
                if self.begun {
                    self.broke = Some("the engine sent what is no output".to_owned());
                } else {
                    self.raw = true;
                    each(2, &text);
                }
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
            if kind <= 2
                && let Some(program) = self.perhaps.take()
            {
                each(2, &program);
            }
            match kind {
                2 if why(body).is_some() => self.perhaps = Some(body.to_vec()),
                0..=2 => each(kind, body),
                3 => {
                    let said = String::from_utf8_lossy(body).trim().to_owned();
                    self.broke = Some(why(body).unwrap_or(said));
                    self.held.clear();
                    return;
                }
                _ => {}
            }
            self.held.drain(..end);
        }
    }

    /// Why the stream broke, as the engine said it, now that no more comes.
    pub(super) fn broke(&mut self) -> Option<String> {
        self.broke.take().or_else(|| why(&self.perhaps.take()?))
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
            (got, f.broke())
        };
        assert_eq!(by(3), by(all.len()));
        by(all.len())
    }

    #[test]
    fn a_stream_that_the_engine_says_broke_is_broken_off() {
        let out = || vec![(1, "a\n".to_owned())];
        let why = |why: &str| Some(why.to_owned());
        let a = || frame(1, "a\n");
        assert_eq!(
            told(&[a(), frame(3, "doze-containers: no more")]),
            (out(), why("no more"))
        );
        assert_eq!(
            told(&[frame(3, "error from daemon")]),
            (vec![], why("error from daemon"))
        );
        assert_eq!(
            told(&[a(), frame(2, "doze-containers: no more\n")]),
            (out(), why("no more"))
        );
        let lost = "\r\ndoze-containers: a panic\r\ndoze: perhaps the last bytes of output are missing here.\r\n";
        assert_eq!(told(&[a(), frame(2, lost)]), (out(), why("a panic")));
        // What is no frame, after frames.
        assert!(told(&[a(), b"what is this".to_vec()]).1.is_some());
    }

    #[test]
    fn a_program_may_write_such_a_line_and_go_on() {
        let line = "doze-containers: mine\n";
        let (got, broke) = told(&[frame(2, line), frame(1, "b\n")]);
        assert_eq!(got, [(2, line.to_owned()), (1, "b\n".to_owned())]);
        assert_eq!(broke, None);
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
