//! The uncompressed stream, hashed and counted as the tar reader pulls it.

use std::io::{self, Read};

use crate::digest::{Algorithm, Digest, Verifier};

pub(super) struct Tee<'a> {
    inner: Box<dyn Read + 'a>,
    verifier: Verifier,
    count: u64,
    max: u64,
    over: bool,
}

impl<'a> Tee<'a> {
    pub(super) fn new(inner: Box<dyn Read + 'a>, max: u64) -> Self {
        Self {
            inner,
            verifier: Verifier::new(Algorithm::Sha256),
            count: 0,
            max,
            over: false,
        }
    }

    /// Whether the stream ran past the limit (a read then failed; this says why).
    pub(super) fn over(&self) -> bool {
        self.over
    }

    pub(super) fn count(&self) -> u64 {
        self.count
    }

    pub(super) fn finish(self) -> (Digest, u64) {
        (self.verifier.finish(), self.count)
    }
}

impl Read for Tee<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count = self.count.saturating_add(n as u64);
        if self.count > self.max {
            self.over = true;
            return Err(io::Error::other("layer larger than the limit"));
        }
        self.verifier.update(buf.get(..n).unwrap_or_default());
        Ok(n)
    }
}
