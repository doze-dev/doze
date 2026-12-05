//! A tar reader for layers: ustar, GNU long names and PAX, read the way Go's `archive/tar` (Docker's reader) reads them.
//!
//! Written here and not taken from a library because a layer's extended attributes are binary (file capabilities), PAX
//! records are length-prefixed for that reason, and the reader this workspace otherwise uses splits them on newlines.
//! It never seeks, holds at most one header's worth of metadata, and treats every number in the archive as hostile.

use std::io::{self, Read};

use crate::error::Error;

const BLOCK: usize = 512;

/// What one archive member is, after long names and PAX records have been applied.
#[derive(Debug, Default)]
pub(super) struct Member {
    /// The type flag: `b'0'` a file, `b'5'` a directory, and so on.
    pub flag: u8,
    pub path: Vec<u8>,
    pub link: Vec<u8>,
    /// The size of the body that follows (zero for everything that is not a file).
    pub size: u64,
    pub mode: u64,
    pub uid: u64,
    pub gid: u64,
    pub mtime: i64,
    pub major: u64,
    pub minor: u64,
    pub xattrs: Vec<(Vec<u8>, Vec<u8>)>,
}

/// What long-name and PAX members said about the member that follows them.
#[derive(Debug, Default)]
struct Pending {
    path: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
    size: Option<u64>,
    uid: Option<u64>,
    gid: Option<u64>,
    mtime: Option<i64>,
    xattrs: Vec<(Vec<u8>, Vec<u8>)>,
}

pub(super) struct Reader<R> {
    inner: R,
    /// Bytes of the current member's body not yet read.
    body: u64,
    /// Padding after it, up to the next block.
    pad: u64,
    /// The most bytes of metadata (a long name, a PAX header) taken into memory for one member.
    max_meta: usize,
}

fn bad(what: &str) -> Error {
    Error::BadLayer(what.to_owned())
}

impl<R: Read> Reader<R> {
    pub(super) fn new(inner: R, max_meta: usize) -> Self {
        Self {
            inner,
            body: 0,
            pad: 0,
            max_meta,
        }
    }

    /// The next member, or `None` at the end of the archive. What was left of the previous body is passed over.
    pub(super) fn next(&mut self) -> Result<Option<Member>, Error> {
        let mut pending = Pending::default();
        loop {
            self.skip_rest()?;
            let Some(block) = self.block()? else {
                return Ok(None);
            };
            let mut member = parse_header(&block)?;
            match member.flag {
                b'L' => pending.path = Some(trim_nul(self.meta(member.size)?)),
                b'K' => pending.link = Some(trim_nul(self.meta(member.size)?)),
                b'x' => pax(&self.meta(member.size)?, &mut pending)?,
                b'g' => self.set_body(member.size),
                b'S' => return Err(bad("a sparse file, which no image builder writes")),
                _ => {
                    apply(&mut member, pending);
                    self.set_body(member.size);
                    return Ok(Some(member));
                }
            }
        }
    }

    /// The body of the member `next` just returned.
    pub(super) fn body(&mut self) -> Body<'_, R> {
        Body { reader: self }
    }

    fn set_body(&mut self, size: u64) {
        self.body = size;
        self.pad = (BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64;
    }

    fn skip_rest(&mut self) -> Result<(), Error> {
        let rest = self.body.saturating_add(self.pad);
        if rest > 0 {
            let skipped = io::copy(&mut (&mut self.inner).take(rest), &mut io::sink())?;
            // The padding of the last member may be missing from an archive cut exactly at its data.
            if skipped < self.body {
                return Err(bad("archive cut short inside a file"));
            }
        }
        (self.body, self.pad) = (0, 0);
        Ok(())
    }

    /// One header block; `None` at the end marker (a block of zeros) or a clean end of the stream.
    fn block(&mut self) -> Result<Option<[u8; BLOCK]>, Error> {
        let mut block = [0u8; BLOCK];
        let mut got = 0;
        while got < BLOCK {
            match self.inner.read(block.get_mut(got..).unwrap_or_default()) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        match got {
            0 => Ok(None),
            BLOCK if block.iter().all(|b| *b == 0) => Ok(None),
            BLOCK => Ok(Some(block)),
            _ => Err(bad("archive cut short inside a header")),
        }
    }

    /// The whole body of a metadata member (a long name, PAX records), bounded.
    fn meta(&mut self, size: u64) -> Result<Vec<u8>, Error> {
        let len = usize::try_from(size).ok().filter(|n| *n <= self.max_meta);
        let len = len.ok_or_else(|| bad("a name or attribute record larger than the limit"))?;
        self.set_body(size);
        let mut out = Vec::with_capacity(len);
        self.body().read_to_end(&mut out)?;
        if out.len() != len {
            return Err(bad("archive cut short inside a header"));
        }
        Ok(out)
    }
}

/// A member's contents; reading stops at its end.
pub(super) struct Body<'a, R> {
    reader: &'a mut Reader<R>,
}

impl<R: Read> Read for Body<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let want = usize::try_from(self.reader.body)
            .unwrap_or(usize::MAX)
            .min(buf.len());
        if want == 0 {
            return Ok(0);
        }
        let n = self
            .reader
            .inner
            .read(buf.get_mut(..want).unwrap_or_default())?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "archive cut short inside a file",
            ));
        }
        self.reader.body -= n as u64;
        Ok(n)
    }
}

fn trim_nul(mut bytes: Vec<u8>) -> Vec<u8> {
    if let Some(end) = bytes.iter().position(|b| *b == 0) {
        bytes.truncate(end);
    }
    bytes
}

fn apply(member: &mut Member, pending: Pending) {
    if let Some(path) = pending.path {
        member.path = path;
    }
    if let Some(link) = pending.link {
        member.link = link;
    }
    member.uid = pending.uid.unwrap_or(member.uid);
    member.gid = pending.gid.unwrap_or(member.gid);
    member.mtime = pending.mtime.unwrap_or(member.mtime);
    member.xattrs = pending.xattrs;
    // As Go does: only a file has a body, whatever a link's or a directory's size field says.
    member.size = match member.flag {
        b'0' | 0 | b'7' => pending.size.unwrap_or(member.size),
        _ => 0,
    };
}

fn field(block: &[u8; BLOCK], start: usize, len: usize) -> &[u8] {
    block.get(start..start + len).unwrap_or_default()
}

fn text(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    bytes.get(..end).unwrap_or_default()
}

/// A numeric field: octal text, or (first bit set) a big-endian binary number, which GNU tar uses for large values.
fn number(bytes: &[u8]) -> Result<u64, Error> {
    if bytes.first().is_some_and(|b| b & 0x80 != 0) {
        let mut value: u64 = 0;
        for (i, b) in bytes.iter().enumerate() {
            let b = if i == 0 { b & 0x7f } else { *b };
            if value >> 56 != 0 {
                return Err(bad("a number too large"));
            }
            value = value << 8 | u64::from(b);
        }
        return Ok(value);
    }
    let digits = bytes
        .iter()
        .copied()
        .skip_while(|b| *b == b' ')
        .take_while(|b| *b != 0 && *b != b' ');
    let mut value: u64 = 0;
    for b in digits {
        if !(b'0'..=b'7').contains(&b) || value >> 61 != 0 {
            return Err(bad("a header field that is not a number"));
        }
        value = value << 3 | u64::from(b - b'0');
    }
    Ok(value)
}

fn parse_header(block: &[u8; BLOCK]) -> Result<Member, Error> {
    let stored = number(field(block, 148, 8))?;
    let sum = |signed: bool| -> u64 {
        let byte = |(i, b): (usize, &u8)| -> i64 {
            match ((148..156).contains(&i), signed) {
                (true, _) => 32,
                (false, false) => i64::from(*b),
                (false, true) => i64::from(*b as i8),
            }
        };
        block
            .iter()
            .enumerate()
            .map(byte)
            .sum::<i64>()
            .unsigned_abs()
    };
    if stored != sum(false) && stored != sum(true) {
        return Err(bad("a header whose checksum is wrong"));
    }
    let mut path = text(field(block, 0, 100)).to_vec();
    let posix = field(block, 257, 6) == b"ustar\0";
    let prefix = text(field(block, 345, 155));
    if posix && !prefix.is_empty() {
        path = [prefix, b"/", &path].concat();
    }
    let flag = field(block, 156, 1).first().copied().unwrap_or(0);
    let devices = matches!(flag, b'3' | b'4');
    Ok(Member {
        flag,
        path,
        link: text(field(block, 157, 100)).to_vec(),
        size: number(field(block, 124, 12))?,
        mode: number(field(block, 100, 8))?,
        uid: number(field(block, 108, 8))?,
        gid: number(field(block, 116, 8))?,
        mtime: i64::try_from(number(field(block, 136, 12))?).unwrap_or(i64::MAX),
        major: if devices {
            number(field(block, 329, 8))?
        } else {
            0
        },
        minor: if devices {
            number(field(block, 337, 8))?
        } else {
            0
        },
        xattrs: Vec::new(),
    })
}

/// PAX records: `<length> <key>=<value>\n`, the length counting the whole record, so a value may hold any byte.
fn pax(mut data: &[u8], pending: &mut Pending) -> Result<(), Error> {
    while !data.is_empty() {
        let space = data
            .iter()
            .position(|b| *b == b' ')
            .ok_or_else(|| bad("a malformed PAX record"))?;
        let digits = std::str::from_utf8(data.get(..space).unwrap_or_default()).ok();
        let len = digits
            .and_then(|d| d.parse::<usize>().ok())
            .filter(|n| *n > space + 1 && *n <= data.len());
        let len = len.ok_or_else(|| bad("a malformed PAX record"))?;
        let record = data.get(space + 1..len - 1).unwrap_or_default();
        if data.get(len - 1) != Some(&b'\n') {
            return Err(bad("a malformed PAX record"));
        }
        let eq = record
            .iter()
            .position(|b| *b == b'=')
            .ok_or_else(|| bad("a malformed PAX record"))?;
        let (key, value) = (
            record.get(..eq).unwrap_or_default(),
            record.get(eq + 1..).unwrap_or_default(),
        );
        pax_record(key, value, pending)?;
        data = data.get(len..).unwrap_or_default();
    }
    Ok(())
}

fn pax_record(key: &[u8], value: &[u8], pending: &mut Pending) -> Result<(), Error> {
    let number = || -> Result<u64, Error> {
        let text = std::str::from_utf8(value).ok();
        text.and_then(|v| v.parse().ok())
            .ok_or_else(|| bad("a PAX number that is not one"))
    };
    match key {
        b"path" => pending.path = Some(value.to_vec()),
        b"linkpath" => pending.link = Some(value.to_vec()),
        b"size" => pending.size = Some(number()?),
        b"uid" => pending.uid = Some(number()?),
        b"gid" => pending.gid = Some(number()?),
        b"mtime" => {
            // seconds, with a fraction this crate has no use for; may be negative
            let whole = std::str::from_utf8(value)
                .ok()
                .and_then(|v| v.split('.').next());
            let seconds = whole.and_then(|v| v.parse().ok());
            pending.mtime = Some(seconds.ok_or_else(|| bad("a PAX time that is not a number"))?);
        }
        _ if key.starts_with(b"GNU.sparse.") => {
            return Err(bad("a sparse file, which no image builder writes"));
        }
        _ => {
            if let Some(name) = key.strip_prefix(b"SCHILY.xattr.") {
                pending.xattrs.push((name.to_vec(), value.to_vec()));
            }
        }
    }
    Ok(())
}
