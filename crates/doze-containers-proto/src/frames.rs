//! The bytes of a dial-port connection after its `PortDial` line, each way: frames, each a length (4 bytes,
//! big-endian) and that many bytes, and one empty frame at their end (the half-close of that direction). The
//! agent's direction begins with [`crate::guest::DIAL_CONNECTED`] before its frames.
//!
//! The end is a frame and not the connection's half-close because Virtualization.framework now and then does not
//! pass a guest's half-close on to the host: the host's end then reads nothing more, and an HTTP/1.0 client that
//! reads to the end waits until it gives up (measured: 1 connection in 2,000 to 4,000, each stalled 10 s). With
//! both ends as frames the connection is whole after a session, and carries the next one: another `PortDial`
//! line, after both end frames.
//!
//! A stream session (see [`crate::guest::PortDial`]) is framed the same way after its hello line, with no
//! answer byte: the agent's first frames carry its hello line (or an `err` line), then the process's bytes.

/// The longest frame the agent sends, and the longest the engine takes: 1 MiB.
pub const MAX_FRAME: usize = 1 << 20;

/// The 4 bytes before a frame of `len` bytes; `header(0)` is the end.
#[must_use]
pub fn header(len: u32) -> [u8; 4] {
    len.to_be_bytes()
}

/// The stream of frames went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// A frame said it was longer than [`MAX_FRAME`].
    #[error("a frame of {0} bytes is longer than the most there may be")]
    TooLong(u32),
}

/// Takes frames apart as their bytes arrive, in pieces of any size.
#[derive(Debug, Default, Clone)]
pub struct Deframer {
    head: [u8; 4],
    /// Bytes of the header held so far.
    have: usize,
    /// Bytes of the current frame still to come.
    left: usize,
    ended: bool,
}

impl Deframer {
    /// A deframer at the start of the stream.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the end frame has come.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Takes `data`, gives each run of payload to `out` in order, and stops at the end frame: says how many of
    /// the bytes it used (all of them, unless the end frame came before the last; what follows it is not the
    /// frames'). [`Deframer::ended`] says whether the end has come.
    ///
    /// # Errors
    /// [`FrameError`] when the frames are not well formed; `out`'s error, given back as it is, as `Ok(Err(..))`.
    pub fn feed<E>(
        &mut self,
        data: &[u8],
        mut out: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<Result<usize, E>, FrameError> {
        let mut rest = data;
        while !rest.is_empty() && !self.ended {
            if self.left > 0 {
                let n = self.left.min(rest.len());
                let (payload, after) = rest.split_at(n);
                if let Err(e) = out(payload) {
                    return Ok(Err(e));
                }
                self.left -= n;
                rest = after;
                continue;
            }
            let n = (4 - self.have).min(rest.len());
            let (part, after) = rest.split_at(n);
            if let Some(slot) = self.head.get_mut(self.have..self.have + n) {
                slot.copy_from_slice(part);
            }
            self.have += n;
            rest = after;
            if self.have == 4 {
                self.have = 0;
                let len = u32::from_be_bytes(self.head);
                if len == 0 {
                    self.ended = true;
                } else if usize::try_from(len).map_or(true, |len| len > MAX_FRAME) {
                    return Err(FrameError::TooLong(len));
                } else {
                    self.left = usize::try_from(len).unwrap_or(0);
                }
            }
        }
        Ok(Ok(data.len() - rest.len()))
    }
}

/// Writes `payload` into `buffer` as one frame after what is there (an empty payload is the end frame). A
/// payload is at most [`MAX_FRAME`] bytes; what is longer is cut there.
pub fn push_frame(buffer: &mut Vec<u8>, payload: &[u8]) {
    let payload = payload.get(..MAX_FRAME).unwrap_or(payload);
    buffer.extend_from_slice(&header(u32::try_from(payload.len()).unwrap_or(0)));
    buffer.extend_from_slice(payload);
}
