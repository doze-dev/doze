//! The image file being written: appended to in order, with blocks set aside to be filled in later.

use doze_fs::fs::FsFile;

use super::format::BLOCK;
use crate::error::Error;

const BUFFER: usize = 1 << 20;

pub(super) struct Out<'a, W: FsFile> {
    file: &'a W,
    /// Where the buffer starts in the file.
    start: u64,
    buf: Vec<u8>,
}

impl<'a, W: FsFile> Out<'a, W> {
    /// An image that starts with its first block set aside (the superblock lives there).
    pub(super) fn new(file: &'a W) -> Self {
        Self {
            file,
            start: BLOCK,
            buf: Vec::with_capacity(BUFFER),
        }
    }

    /// The offset the next appended byte lands at.
    pub(super) fn pos(&self) -> u64 {
        self.start + self.buf.len() as u64
    }

    /// The number of the block the next appended byte lands in; the position must be on a block boundary.
    pub(super) fn block(&self) -> Result<u32, Error> {
        u32::try_from(self.pos() / BLOCK)
            .map_err(|_| Error::Unsupported("an image larger than 16 TiB".into()))
    }

    pub(super) fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.buf.extend_from_slice(bytes);
        if self.buf.len() >= BUFFER {
            self.flush()
        } else {
            Ok(())
        }
    }

    /// Moves to `pos` (not behind the current position), leaving zeros between.
    pub(super) fn pad_to(&mut self, pos: u64) -> Result<(), Error> {
        let gap = pos.saturating_sub(self.pos());
        if gap > BUFFER as u64 {
            self.flush()?;
            self.start = pos;
        } else {
            self.buf.resize(self.buf.len() + gap as usize, 0);
        }
        Ok(())
    }

    pub(super) fn pad_to_block(&mut self) -> Result<(), Error> {
        self.pad_to(self.pos().next_multiple_of(BLOCK))
    }

    /// Sets aside `count` whole blocks at the current (block-aligned) position and returns the first one's number.
    pub(super) fn reserve(&mut self, count: u64) -> Result<u32, Error> {
        let first = self.block()?;
        self.pad_to(self.pos() + count * BLOCK)?;
        self.block()?;
        Ok(first)
    }

    /// Writes into a place set aside earlier.
    pub(super) fn write_at(&mut self, pos: u64, bytes: &[u8]) -> Result<(), Error> {
        self.flush()?;
        Ok(self.file.write_all_at(bytes, pos)?)
    }

    pub(super) fn flush(&mut self) -> Result<(), Error> {
        if !self.buf.is_empty() {
            self.file.write_all_at(&self.buf, self.start)?;
            self.start += self.buf.len() as u64;
            self.buf.clear();
        }
        Ok(())
    }

    /// Ends the image at a block boundary, makes the file exactly that long, and flushes it to disk.
    pub(super) fn finish(mut self) -> Result<u64, Error> {
        self.pad_to_block()?;
        self.flush()?;
        self.file.set_len(self.start)?;
        self.file.sync_data()?;
        Ok(self.start)
    }
}
