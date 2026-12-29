//! The framing: one JSON value per line, sans-IO.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::common::{ErrorCode, Fault};

/// The longest line that the agent in the virtual machine reads, and that [`encode`] and [`Decoder`] take. A frame is small by
/// design: bytes travel on stream connections. An engine's answer may be longer: [`MAX_ANSWER`].
pub const MAX_LINE: usize = 1 << 20;

/// The longest line that a client reads from an engine: a list has all the containers there are, with all their variables. It
/// is what a doze daemon may send too.
pub const MAX_ANSWER: usize = 64 << 20;

/// One value as a line, newline included.
///
/// # Errors
/// A value that cannot be JSON (none of this crate's types), or one whose line would be over [`MAX_LINE`].
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, Fault> {
    let mut line =
        serde_json::to_vec(value).map_err(|e| Fault::new(ErrorCode::Internal, e.to_string()))?;
    if line.len() >= MAX_LINE {
        return Err(Fault::new(
            ErrorCode::Invalid,
            format!("a frame of {} bytes; the limit is {MAX_LINE}", line.len()),
        ));
    }
    line.push(b'\n');
    Ok(line)
}

/// Bytes in, lines out, however the bytes were cut up on the way.
#[derive(Debug, Default)]
pub struct Decoder {
    pending: Vec<u8>,
    /// Bytes of an over-long line still to be thrown away.
    discarding: bool,
}

impl Decoder {
    /// An empty decoder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes more bytes and calls `each` with every whole line now available, without its newline. A line over
    /// [`MAX_LINE`] is not buffered: it is reported once as `Err` and skipped to its end.
    pub fn push(&mut self, mut bytes: &[u8], mut each: impl FnMut(Result<&[u8], Fault>)) {
        while let Some(at) = bytes.iter().position(|b| *b == b'\n') {
            let (head, rest) = bytes.split_at(at);
            bytes = rest.get(1..).unwrap_or_default();
            if std::mem::take(&mut self.discarding) {
                continue;
            }
            if self.pending.len() + head.len() > MAX_LINE {
                each(Err(too_long()));
            } else if self.pending.is_empty() {
                each(Ok(trim(head)));
            } else {
                self.pending.extend_from_slice(head);
                each(Ok(trim(&self.pending)));
            }
            self.pending.clear();
        }
        if self.discarding {
            return;
        }
        if self.pending.len() + bytes.len() > MAX_LINE {
            self.pending.clear();
            self.discarding = true;
            each(Err(too_long()));
        } else {
            self.pending.extend_from_slice(bytes);
        }
    }

    /// Bytes held that have not yet ended in a newline.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
}

fn too_long() -> Fault {
    Fault::new(
        ErrorCode::Invalid,
        format!("a line longer than {MAX_LINE} bytes"),
    )
}

fn trim(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// One line as a value.
///
/// # Errors
/// Not JSON, or not of this shape.
pub fn decode<T: DeserializeOwned>(line: &[u8]) -> Result<T, Fault> {
    serde_json::from_slice(line).map_err(|e| {
        Fault::new(
            ErrorCode::Invalid,
            format!("a frame that does not parse: {e}"),
        )
    })
}
