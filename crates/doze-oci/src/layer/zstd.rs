//! A zstd stream of any number of frames, with skippable frames passed over (`zstd:chunked` layers have both).

use std::io::{self, Read};

use ruzstd::decoding::{FrameDecoder, StreamingDecoder};

const SKIPPABLE_LOW: u32 = 0x184D_2A50;
const SKIPPABLE_HIGH: u32 = 0x184D_2A5F;

/// A reader that can be handed bytes back, so a frame's magic number can be looked at before a decoder takes it.
struct Unread<R> {
    inner: R,
    back: Vec<u8>,
}

impl<R: Read> Read for Unread<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.back.is_empty() {
            return self.inner.read(buf);
        }
        let n = self.back.len().min(buf.len());
        for (dst, src) in buf.iter_mut().zip(self.back.drain(..n)) {
            *dst = src;
        }
        Ok(n)
    }
}

enum State<R: Read> {
    Between(Unread<R>),
    Frame(Box<StreamingDecoder<Unread<R>, FrameDecoder>>),
    Done,
}

pub(super) struct Frames<R: Read> {
    state: State<R>,
}

impl<R: Read> Frames<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            state: State::Between(Unread {
                inner,
                back: Vec::new(),
            }),
        }
    }
}

/// Reads up to `want` bytes, fewer only at the end of the stream.
fn fill(r: &mut impl Read, want: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(want);
    r.take(want as u64).read_to_end(&mut out)?;
    Ok(out)
}

/// Positions `r` at the next frame that holds data; `false` at the end of the stream.
fn next_frame<R: Read>(r: &mut Unread<R>) -> io::Result<bool> {
    loop {
        let magic = fill(r, 4)?;
        let Ok(bytes) = <[u8; 4]>::try_from(magic.as_slice()) else {
            return if magic.is_empty() {
                Ok(false)
            } else {
                Err(io::Error::other("zstd stream cut short"))
            };
        };
        if !(SKIPPABLE_LOW..=SKIPPABLE_HIGH).contains(&u32::from_le_bytes(bytes)) {
            r.back = magic;
            return Ok(true);
        }
        let len = fill(r, 4)?;
        let Ok(len) = <[u8; 4]>::try_from(len.as_slice()) else {
            return Err(io::Error::other("zstd stream cut short"));
        };
        let len = u64::from(u32::from_le_bytes(len));
        if io::copy(&mut r.by_ref().take(len), &mut io::sink())? != len {
            return Err(io::Error::other("zstd stream cut short"));
        }
    }
}

impl<R: Read> Read for Frames<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            match std::mem::replace(&mut self.state, State::Done) {
                State::Done => return Ok(0),
                State::Between(mut r) => {
                    if next_frame(&mut r)? {
                        let decoder = StreamingDecoder::new(r)
                            .map_err(|e| io::Error::other(e.to_string()))?;
                        self.state = State::Frame(Box::new(decoder));
                    }
                }
                State::Frame(mut decoder) => {
                    let n = decoder.read(buf)?;
                    if n > 0 {
                        self.state = State::Frame(decoder);
                        return Ok(n);
                    }
                    self.state = State::Between(decoder.into_inner());
                }
            }
        }
    }
}
