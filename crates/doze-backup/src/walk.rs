//! A tar looked at while it goes by, to know that it is a whole one: whole entries, and then the mark of its end. The
//! engine ends an archive that it could not finish (a file that it cannot read, a full disk) as it ends any other, only
//! without that mark, so what comes over its socket is not known to be whole by its end alone.

use std::io::{self, Read, Write};
use tar::{EntryType, Header, PaxExtensions};

const BLOCK: usize = 512;
/// The most of an entry's extended header that is kept to be read: it has names and numbers in it, never data.
const EXTENDED_MOST: u64 = 1 << 20;

/// Where in a tar this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// An entry's header is next, or the mark of the end.
    Header,
    /// Another block of the map of a file with holes.
    Holes,
    /// So many bytes of an entry and of what fills its last block are left; `true`: an extended header's.
    Entry(u64, bool),
    /// The first of the two empty blocks went by.
    Ending,
    Over,
}

#[derive(Debug)]
pub(crate) struct Walk {
    at: At,
    /// The block that is not all there yet.
    block: Vec<u8>,
    /// The bytes of the entry whose header went by.
    size: u64,
    extended: Vec<u8>,
    /// The size an extended header gives the entry after it.
    said: Option<u64>,
}

fn broken(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

impl Walk {
    pub(crate) fn new() -> Walk {
        Walk {
            at: At::Header,
            block: Vec::with_capacity(BLOCK),
            size: 0,
            extended: Vec::new(),
            said: None,
        }
    }

    /// The next bytes of it.
    pub(crate) fn sees(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let most = match self.at {
                At::Entry(left, _) => usize::try_from(left).unwrap_or(usize::MAX),
                _ => BLOCK - self.block.len(),
            };
            let (now, later) = bytes.split_at(most.min(bytes.len()));
            bytes = later;
            if let At::Entry(left, extended) = self.at {
                if extended {
                    self.extended.extend_from_slice(now);
                }
                match left - now.len() as u64 {
                    0 => self.entry_over(extended)?,
                    left => self.at = At::Entry(left, extended),
                }
                continue;
            }
            self.block.extend_from_slice(now);
            if self.block.len() == BLOCK {
                let block = std::mem::take(&mut self.block);
                self.block_over(&block)?;
            }
        }
        Ok(())
    }

    fn block_over(&mut self, block: &[u8]) -> io::Result<()> {
        let empty = block.iter().all(|b| *b == 0);
        match self.at {
            At::Header if empty => self.at = At::Ending,
            At::Ending if empty => self.at = At::Over,
            At::Ending => return Err(broken("the archive has an empty block in the middle")),
            At::Header => self.header(block)?,
            // Byte 504 of such a block says whether there is another.
            At::Holes if block.get(504).is_some_and(|more| *more != 0) => {}
            At::Holes => self.data(false),
            // What fills the last record.
            At::Over | At::Entry(..) => {}
        }
        Ok(())
    }

    fn header(&mut self, block: &[u8]) -> io::Result<()> {
        let mut h = Header::new_old();
        h.as_mut_bytes().copy_from_slice(block);
        let sum = |all: u32, (n, b): (usize, &u8)| {
            let own = (148..156).contains(&n);
            all + u32::from(if own { b' ' } else { *b })
        };
        if h.cksum()? != block.iter().enumerate().fold(0, sum) {
            return Err(broken(
                "the archive is broken: an entry does not begin where it should",
            ));
        }
        let extended = h.entry_type() == EntryType::XHeader;
        self.size = match self.said.take() {
            Some(said) if !extended => said,
            _ => h.entry_size()?,
        };
        if extended && self.size > EXTENDED_MOST {
            return Err(broken("the archive is broken: a header that is too long"));
        }
        if h.entry_type() == EntryType::GNUSparse && block.get(482).is_some_and(|more| *more != 0) {
            self.at = At::Holes;
        } else {
            self.data(extended);
        }
        Ok(())
    }

    /// The entry's bytes are next.
    fn data(&mut self, extended: bool) {
        self.extended.clear();
        self.at = match self.size.checked_next_multiple_of(BLOCK as u64) {
            Some(0) => At::Header,
            Some(all) => At::Entry(all, extended),
            // More than there is of anything: the end never comes.
            None => At::Entry(u64::MAX, false),
        };
    }

    fn entry_over(&mut self, extended: bool) -> io::Result<()> {
        self.at = At::Header;
        if extended {
            self.extended
                .truncate(usize::try_from(self.size).unwrap_or(usize::MAX));
            for one in PaxExtensions::new(&self.extended) {
                let one = one?;
                if one.key().is_ok_and(|k| k == "size") {
                    let said = one.value().ok().and_then(|v| v.parse().ok());
                    self.said =
                        Some(said.ok_or_else(|| broken("the archive has a size that is none"))?);
                }
            }
        }
        Ok(())
    }

    /// Nothing comes after this: it is an error when there should have.
    pub(crate) fn ends(&self) -> io::Result<()> {
        if self.at == At::Over {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "it was not read to its end: whoever read it stopped before all of it was there",
        ))
    }
}

/// A tar that is read, and is an error where it ends before its end.
#[derive(Debug)]
pub(crate) struct Whole<R> {
    from: R,
    walk: Walk,
}

impl<R> Whole<R> {
    pub(crate) fn of(from: R) -> Whole<R> {
        let walk = Walk::new();
        Whole { from, walk }
    }
}

impl<R: Read> Read for Whole<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(buf)?;
        if n == 0 && !buf.is_empty() {
            self.walk.ends()?;
        }
        self.walk.sees(buf.get(..n).unwrap_or_default())?;
        Ok(n)
    }
}

/// The same of one that is written: [`Walk::ends`] is asked at its end.
pub(crate) struct Seen<'a> {
    pub(crate) to: &'a mut dyn Write,
    pub(crate) walk: Walk,
}

impl Write for Seen<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.to.write(buf)?;
        self.walk.sees(buf.get(..n).unwrap_or_default())?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
