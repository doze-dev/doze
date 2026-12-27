//! A backup being written: a plain tar, its README first and its manifest last, made beside its place and named once it
//! is whole. Nobody but its owner reads it.
//!
//! Each part is a gzip'd tar whose size is not known before it is written, so its header is written again after it.

use crate::manifest::{self, Manifest, Part};
use crate::settled;
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, BufWriter, Read as _, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const BLOCK: u64 = 512;
/// Longer than the moment between a file's making and its lock.
const BEING_MADE: Duration = Duration::from_secs(20);
/// Said to whoever opens the file without doze.
const README: &str = include_str!("readme.txt");

/// One that is not finished goes when this is dropped.
#[derive(Debug)]
pub struct Written {
    file: BufWriter<File>,
    /// Where the next entry begins.
    at: u64,
    making: PathBuf,
    path: PathBuf,
    whole: bool,
    parts: usize,
    /// Seconds since 1970, for the entries.
    now: u64,
}

impl Written {
    /// One that will be at `path`, whose folder is there. The name is its own from here on: it has a file beside it that
    /// it alone may write to.
    ///
    /// # Errors
    /// The file cannot be made; [`io::ErrorKind::AlreadyExists`]: there is one of that name, or one being written.
    pub fn begin(path: &Path) -> io::Result<Written> {
        let mut making = path.as_os_str().to_owned();
        making.push(".part");
        let making = PathBuf::from(making);
        let file = reserved(path, &making)?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let mut w = Written {
            file: BufWriter::with_capacity(256 << 10, file),
            at: 0,
            making,
            path: path.to_owned(),
            whole: false,
            parts: 0,
            now: now.map_or(0, |d| d.as_secs()),
        };
        w.entry("README.txt", README.as_bytes())?;
        Ok(w)
    }

    /// Where it is once it is finished.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How many parts are in it.
    #[must_use]
    pub fn parts(&self) -> usize {
        self.parts
    }

    fn header(&self, name: &str, size: u64) -> io::Result<tar::Header> {
        // Long names fit, and a size over 8 GiB does.
        let mut h = tar::Header::new_ustar();
        h.set_path(name)?;
        h.set_mode(0o600);
        h.set_mtime(self.now);
        h.set_size(size);
        h.set_cksum();
        Ok(h)
    }

    fn entry(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let size = bytes.len() as u64;
        self.file.write_all(self.header(name, size)?.as_bytes())?;
        self.file.write_all(bytes)?;
        self.over(size)
    }

    /// The entry's last block filled up.
    fn over(&mut self, size: u64) -> io::Result<()> {
        let short = size.next_multiple_of(BLOCK) - size;
        self.at += BLOCK + size + short;
        self.file
            .write_all(&vec![0; usize::try_from(short).unwrap_or(0)])
    }

    /// What `pack` writes, a tar, as the entry `name`; `part` says then what it is.
    ///
    /// # Errors
    /// `pack` failed, or the disk is full. The file is of no use then.
    pub fn part(
        &mut self,
        name: &str,
        part: &mut Part,
        pack: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        self.file.write_all(self.header(name, 0)?.as_bytes())?;
        {
            let stored = Counted::on(&mut self.file);
            // The fastest: a local copy is waited for, and is not kept long.
            let mut gz = Counted::on(GzEncoder::new(stored, Compression::fast()));
            pack(&mut gz)?;
            part.bytes = gz.bytes;
            let stored = gz.to.finish()?;
            part.stored = stored.bytes;
            part.sha256 = hex::encode(stored.hash.finalize());
        }
        part.file = Some(name.to_owned());
        self.parts += 1;
        let size = part.stored;
        let header = self.header(name, size)?;
        self.file.seek(SeekFrom::Start(self.at))?;
        self.file.write_all(header.as_bytes())?;
        self.file.seek(SeekFrom::End(0))?;
        self.over(size)
    }

    /// The manifest, and with it the whole of the file in its place.
    ///
    /// # Errors
    /// The disk is full, or the place is not to be written to.
    pub fn finish(mut self, manifest: &Manifest) -> io::Result<()> {
        let mut text = serde_json::to_vec_pretty(manifest).map_err(io::Error::other)?;
        text.push(b'\n');
        self.entry(manifest::NAME, &text)?;
        self.file.write_all(&[0; 2 * BLOCK as usize])?;
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        if self.path.exists() {
            return Err(taken(&self.path));
        }
        std::fs::rename(&self.making, &self.path)?;
        self.whole = true;
        self.path.parent().map_or(Ok(()), settled::folder)
    }
}

/// The file `making`, made by this and locked for as long as it is open, with nothing at `path`. Whoever finishes a
/// backup had its `making` until then, so none can come to be at `path` once this has it.
fn reserved(path: &Path, making: &Path) -> io::Result<File> {
    let new = || File::options().write(true).create_new(true).open(making);
    let made = match new() {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && is_left(making) => {
            std::fs::remove_file(making)?;
            new()
        }
        made => made,
    };
    drop(made?);
    doze_os::fs::write_private(making, b"")?;
    let file = File::options().write(true).open(making)?;
    file.lock()?;
    if path.exists() {
        drop(file);
        let _ = std::fs::remove_file(making);
        return Err(taken(path));
    }
    Ok(file)
}

fn taken(path: &Path) -> io::Error {
    let what = format!("{} is there already", doze_os::fs::shown(path));
    io::Error::new(io::ErrorKind::AlreadyExists, what)
}

/// Nobody writes the unfinished backup at `making`: whoever does has it locked, but for the moment in which it is made.
pub(crate) fn is_left(making: &Path) -> bool {
    let made = std::fs::metadata(making).and_then(|m| m.modified());
    let old = made.ok().and_then(|m| m.elapsed().ok());
    // To read too, for a pipe by that name is waited for otherwise.
    let file = File::options().read(true).write(true).open(making);
    old.is_some_and(|o| o > BEING_MADE)
        && file.is_ok_and(|f| f.try_lock().is_ok() && f.unlock().is_ok())
}

/// It begins as this writes one, or is empty yet.
pub(crate) fn is_ours(making: &Path) -> bool {
    let mut head = Vec::new();
    let read =
        doze_os::fs::open_lock_to_look(making).and_then(|f| f.take(BLOCK).read_to_end(&mut head));
    read.is_ok() && (head.is_empty() || head.starts_with(b"README.txt\0"))
}

impl Drop for Written {
    fn drop(&mut self) {
        if !self.whole {
            let _ = std::fs::remove_file(&self.making);
        }
    }
}

/// How much went through, and its hash.
struct Counted<W> {
    to: W,
    bytes: u64,
    hash: Sha256,
}

impl<W: Write> Counted<W> {
    fn on(to: W) -> Counted<W> {
        Counted {
            to,
            bytes: 0,
            hash: Sha256::new(),
        }
    }
}

impl<W: Write> Write for Counted<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.to.write(buf)?;
        self.bytes += n as u64;
        self.hash.update(buf.get(..n).unwrap_or_default());
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

#[cfg(test)]
#[path = "written_tests.rs"]
mod tests;
