//! A backup being read. It may be anybody's: nothing in it is believed before it was looked at.

use crate::manifest::{self, FORMAT, Manifest, Part};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The most of a manifest that is read.
const MANIFEST_MOST: u64 = 16 << 20;

/// What there is of an entry, and where in the file.
#[derive(Debug, Clone)]
struct Entry {
    name: String,
    at: u64,
    size: u64,
}

#[derive(Debug, Clone)]
pub struct Opened {
    path: PathBuf,
    entries: Vec<Entry>,
    pub manifest: Manifest,
}

impl Opened {
    /// The one at `path`: its entries found, its manifest read, nothing unpacked.
    ///
    /// # Errors
    /// Why it cannot be restored, for a person: it is no backup, it is cut short, a newer doze made it.
    pub fn at(path: &Path) -> Result<Opened, String> {
        let shown = doze_os::fs::shown(path);
        let file = File::open(path).map_err(|e| format!("{shown} cannot be read: {e}"))?;
        let (entries, manifest) =
            read(BufReader::new(file)).map_err(|why| format!("{shown} {why}"))?;
        Ok(Opened {
            path: path.to_owned(),
            entries,
            manifest,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The bytes of `part` as they are stored.
    fn stored(&self, part: &Part) -> io::Result<impl Read + use<>> {
        let name = part.file.as_deref().unwrap_or_default();
        let found = self.entries.iter().find(|e| e.name == name);
        let e = found.ok_or_else(|| io::Error::other(format!("there is no {name} in it")))?;
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(e.at))?;
        Ok(file.take(e.size))
    }

    /// `part` as the tar it is.
    ///
    /// # Errors
    /// It has none, or the file cannot be read.
    pub fn part(&self, part: &Part) -> io::Result<impl Read + use<>> {
        Ok(BufReader::new(GzDecoder::new(BufReader::new(
            self.stored(part)?,
        ))))
    }

    /// Whether `part` is what its hash says; `stop` ends it.
    ///
    /// # Errors
    /// Why it cannot be restored, for a person.
    pub fn check(&self, part: &Part, stop: crate::Stop<'_>) -> Result<(), String> {
        let name = part.file.as_deref().unwrap_or_default();
        let shown = doze_os::fs::shown(&self.path);
        let hash = || {
            let mut from = doze_volume_copy::Until {
                from: self.stored(part)?,
                stop,
            };
            let (mut hash, mut buf) = (Sha256::new(), vec![0; 256 << 10]);
            loop {
                match from.read(&mut buf)? {
                    0 => return io::Result::Ok(hex::encode(hash.finalize())),
                    n => hash.update(buf.get(..n).unwrap_or_default()),
                }
            }
        };
        let is = hash().map_err(|e| match e.to_string() {
            why if why == crate::STOPPED => why,
            why => format!("{shown} cannot be read: {why}"),
        })?;
        if is == part.sha256 {
            return Ok(());
        }
        Err(format!(
            "{shown} is damaged: {name} in it is not what was written"
        ))
    }
}

// fuzz:parser fuzz_backup
/// The entries and the manifest of a backup; why it is none, to be said after its name.
///
/// # Errors
/// See above.
fn read<R: Read + Seek>(mut from: R) -> Result<(Vec<Entry>, Manifest), String> {
    let none = "is no backup of doze's";
    let entries = entries(&mut from).map_err(|_| none.to_owned())?;
    let Some(m) = entries.iter().find(|e| e.name == manifest::NAME) else {
        return Err(match entries.first() {
            Some(e) if e.name == "README.txt" => {
                "was cut short: it has no manifest.json, which is written last".into()
            }
            _ => none.into(),
        });
    };
    let mut text = Vec::new();
    from.seek(SeekFrom::Start(m.at))
        .and_then(|_| from.take(m.size.min(MANIFEST_MOST)).read_to_end(&mut text))
        .map_err(|e| format!("cannot be read: {e}"))?;
    let bad = |e: serde_json::Error| format!("has a manifest.json that does not read: {e}");
    // Its number alone first: the rest of a newer one may not read here.
    let made: manifest::Made = serde_json::from_slice(&text).map_err(bad)?;
    if made.format > u64::from(FORMAT) {
        return Err("was made by a newer doze: `doze update`, then restore it".into());
    }
    let manifest: Manifest = serde_json::from_slice(&text).map_err(bad)?;
    if let Some(what) = manifest.twice() {
        return Err(format!("is damaged: its manifest.json has {what}"));
    }
    let named = manifest.blocks.iter().flat_map(|b| &b.parts);
    for file in named.filter_map(|p| p.file.as_ref()) {
        if !entries.iter().any(|e| e.name == *file) {
            return Err(format!("is damaged: there is no {file} in it"));
        }
    }
    Ok((entries, manifest))
}

fn entries<R: Read + Seek>(from: &mut R) -> io::Result<Vec<Entry>> {
    let end = from.seek(SeekFrom::End(0))?;
    from.seek(SeekFrom::Start(0))?;
    let mut tar = tar::Archive::new(from);
    let mut all = Vec::new();
    for e in tar.entries_with_seek()? {
        // One cut short in an entry reads up to there: what is missing is the manifest.
        let Ok(e) = e else { break };
        let (at, size) = (e.raw_file_position(), e.size());
        if at.checked_add(size).is_none_or(|over| over > end) {
            break;
        }
        let name = String::from_utf8_lossy(&e.path_bytes()).into_owned();
        all.push(Entry { name, at, size });
    }
    Ok(all)
}

/// For the fuzzer: `bytes` read as a backup.
#[doc(hidden)]
pub fn try_read(bytes: &[u8]) {
    let _ = read(io::Cursor::new(bytes));
}
