use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use doze_fs::fs::{Fs, FsFile, create_dirs_durably};

use crate::digest::{Algorithm, Digest, Verifier};
use crate::error::Error;

const CHUNK: usize = 64 * 1024;

/// What a blob on its way in is called, next to where it will live.
const STAGING: &str = ".ingest-";

/// Content-addressed blobs under one directory.
///
/// ```text
/// <root>/blobs/sha256/<hex>              a whole, verified blob, named by what it hashes to
/// <root>/blobs/sha256/.ingest-<pid>-<n>  a blob on its way in; any of these at open is from a crash and is removed
/// ```
///
/// A blob is written under a staging name, hashed as it goes, flushed, and only then renamed to its address, and the
/// directory is flushed after. So after any crash or power cut a digest's name holds exactly the bytes of that digest
/// or does not exist. It is staged in the directory it will live in so that one flush of that directory makes both its
/// creation and its renaming durable (staged elsewhere, the simulated disk showed an acknowledged blob lost to a power
/// cut). Two writers of the same blob both succeed: the second finds it there.
#[derive(Debug)]
pub struct BlobStore<F: Fs> {
    fs: F,
    root: PathBuf,
    next: AtomicU64,
}

impl<F: Fs> BlobStore<F> {
    /// Opens the store at `root`, making it if need be, and clears what a crash left half-written.
    ///
    /// # Errors
    /// The disk refuses.
    pub fn open(fs: F, root: &Path) -> Result<Self, Error> {
        for algorithm in [Algorithm::Sha256, Algorithm::Sha512] {
            let dir = root.join("blobs").join(algorithm.name());
            create_dirs_durably(&fs, &dir)?;
            for entry in fs.list_dir(&dir)? {
                if entry.name.starts_with(STAGING) {
                    fs.remove_file(&dir.join(&entry.name))?;
                }
            }
        }
        Ok(Self {
            fs,
            root: root.to_owned(),
            next: AtomicU64::new(0),
        })
    }

    /// Where a blob is (or would be) on disk. A digest is hex by construction, so this cannot leave the store.
    #[must_use]
    pub fn path(&self, digest: &Digest) -> PathBuf {
        self.root
            .join("blobs")
            .join(digest.algorithm().name())
            .join(digest.hex())
    }

    /// The size of a blob, or `None` if it is not here.
    ///
    /// # Errors
    /// The disk refuses.
    pub fn size(&self, digest: &Digest) -> Result<Option<u64>, Error> {
        match self.fs.stat(&self.path(digest)) {
            Ok(stat) => Ok(Some(stat.bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Stores `bytes` and says what they are.
    ///
    /// # Errors
    /// The disk refuses.
    pub fn put(&self, bytes: &[u8]) -> Result<Digest, Error> {
        self.put_from(bytes, None, None).map(|(digest, _)| digest)
    }

    /// Stores everything `source` yields, hashing it on the way, and returns its digest and size.
    ///
    /// With `expected`, bytes that hash to anything else are refused and nothing is kept (and its algorithm is the one
    /// used). With `max`, a source longer than that is refused as soon as it runs over.
    ///
    /// # Errors
    /// A mismatch, an overrun, a failed read of the source, or the disk refusing. Nothing is left under `blobs/`.
    pub fn put_from(
        &self,
        source: impl Read,
        expected: Option<&Digest>,
        max: Option<u64>,
    ) -> Result<(Digest, u64), Error> {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        let algorithm = expected.map_or(Algorithm::Sha256, Digest::algorithm);
        let name = format!("{STAGING}{}-{n}", std::process::id());
        let tmp = self.root.join("blobs").join(algorithm.name()).join(name);
        let result = self.ingest(source, &tmp, expected, max);
        if result.is_err() {
            let _ = self.fs.remove_file(&tmp);
        }
        result
    }

    fn ingest(
        &self,
        source: impl Read,
        tmp: &Path,
        expected: Option<&Digest>,
        max: Option<u64>,
    ) -> Result<(Digest, u64), Error> {
        let algorithm = expected.map_or(Algorithm::Sha256, Digest::algorithm);
        let (file, _) = self.fs.open_or_create(tmp)?;
        file.set_len(0)?;
        let (actual, len) = copy_hashing(source, &file, algorithm, max)?;
        if let Some(expected) = expected.filter(|e| **e != actual) {
            return Err(Error::DigestMismatch {
                expected: expected.clone(),
                actual,
            });
        }
        let dest = self.path(&actual);
        if self.size(&actual)? == Some(len) {
            self.fs.remove_file(tmp)?;
            return Ok((actual, len));
        }
        file.sync_data()?;
        self.fs.rename(tmp, &dest)?;
        if let Some(dir) = dest.parent() {
            self.fs.sync_dir(dir)?;
        }
        Ok((actual, len))
    }

    /// Hashes a file that is already on this store's disk (an upload received in pieces) so that it can be taken in
    /// by [`BlobStore::adopt`] without being written a second time. The file is flushed; it is not moved or changed.
    ///
    /// # Errors
    /// [`Error::DigestMismatch`] if `expected` is given and the file is something else, or the disk refusing.
    pub fn check_staged(&self, path: &Path, expected: Option<&Digest>) -> Result<Staged, Error> {
        let algorithm = expected.map_or(Algorithm::Sha256, Digest::algorithm);
        let file = self.fs.open_existing(path)?;
        let (digest, len) = hash_file(&file, algorithm)?;
        if let Some(expected) = expected.filter(|e| **e != digest) {
            return Err(Error::DigestMismatch {
                expected: expected.clone(),
                actual: digest,
            });
        }
        file.sync_data()?;
        Ok(Staged {
            path: path.to_owned(),
            digest,
            len,
        })
    }

    /// Takes a checked file into the store by renaming it: no byte is copied. If the store already has the blob,
    /// the file is removed instead. Either way the file is gone from where it was.
    ///
    /// The caller must not have changed the file since [`BlobStore::check_staged`]; its length is checked again
    /// here as a guard, and [`BlobStore::verify`] remains the proof.
    ///
    /// # Errors
    /// The file changed length or is gone, or the disk refusing. On an error the store holds the whole blob or
    /// nothing under that digest.
    pub fn adopt(&self, staged: Staged) -> Result<(Digest, u64), Error> {
        let Staged { path, digest, len } = staged;
        if self.fs.stat(&path)?.bytes != len {
            return Err(Error::Unsupported(
                "a staged file changed after it was checked".into(),
            ));
        }
        let from_dir = path.parent().map(Path::to_owned).unwrap_or_default();
        if self.size(&digest)? == Some(len) {
            self.fs.remove_file(&path)?;
            self.fs.sync_dir(&from_dir)?;
            return Ok((digest, len));
        }
        let dest = self.path(&digest);
        // The file's name where it is staged must be on disk before it can be renamed durably (see the type's note).
        self.fs.sync_dir(&from_dir)?;
        self.fs.rename(&path, &dest)?;
        if let Some(dir) = dest.parent() {
            self.fs.sync_dir(dir)?;
        }
        self.fs.sync_dir(&from_dir)?;
        Ok((digest, len))
    }

    /// Opens a blob for positioned reads (a layer is streamed, not loaded).
    ///
    /// # Errors
    /// [`Error::NotFound`], or the disk refusing.
    pub fn open_blob(&self, digest: &Digest) -> Result<F::File, Error> {
        match self.fs.open_existing(&self.path(digest)) {
            Ok(file) => Ok(file),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Error::NotFound(digest.clone())),
            Err(e) => Err(e.into()),
        }
    }

    /// The bytes of a small blob (a manifest, a config), refused if it is larger than `max`.
    ///
    /// # Errors
    /// [`Error::NotFound`], [`Error::TooLarge`], or the disk refusing.
    pub fn read(&self, digest: &Digest, max: u64) -> Result<Vec<u8>, Error> {
        let file = self.open_blob(digest)?;
        let len = file.size()?;
        if len > max {
            return Err(Error::TooLarge {
                what: "blob",
                len,
                max,
            });
        }
        let mut out = vec![0; usize::try_from(len).map_err(io::Error::other)?];
        let mut filled = 0;
        while filled < out.len() {
            let got = file.read_at(out.get_mut(filled..).unwrap_or_default(), filled as u64)?;
            if got == 0 {
                break;
            }
            filled += got;
        }
        out.truncate(filled);
        Ok(out)
    }

    /// Hashes a blob again and says whether it is still what its name says (bit rot, a hand edit).
    ///
    /// # Errors
    /// [`Error::NotFound`], or the disk refusing.
    pub fn verify(&self, digest: &Digest) -> Result<bool, Error> {
        let file = self.open_blob(digest)?;
        Ok(hash_file(&file, digest.algorithm())?.0 == *digest)
    }

    /// Removes a blob; says whether it was there. What still refers to it is the caller's to know.
    ///
    /// # Errors
    /// The disk refuses.
    pub fn remove(&self, digest: &Digest) -> Result<bool, Error> {
        let path = self.path(digest);
        let removed = self.fs.remove_file(&path)?;
        if let (true, Some(dir)) = (removed, path.parent()) {
            self.fs.sync_dir(dir)?;
        }
        Ok(removed)
    }

    /// Every blob and its size, in digest order. A file whose name is not a digest is not a blob and is left out.
    ///
    /// # Errors
    /// The disk refuses.
    pub fn list(&self) -> Result<Vec<(Digest, u64)>, Error> {
        let mut out = Vec::new();
        for algorithm in [Algorithm::Sha256, Algorithm::Sha512] {
            let dir = self.root.join("blobs").join(algorithm.name());
            for entry in self.fs.list_dir(&dir)? {
                let Ok(digest) = format!("{}:{}", algorithm.name(), entry.name).parse::<Digest>()
                else {
                    continue;
                };
                if let Some(size) = self.size(&digest)? {
                    out.push((digest, size));
                }
            }
        }
        out.sort();
        Ok(out)
    }
}

/// A file that [`BlobStore::check_staged`] has hashed, ready for [`BlobStore::adopt`].
#[derive(Debug)]
pub struct Staged {
    path: PathBuf,
    digest: Digest,
    len: u64,
}

impl Staged {
    /// What the file hashes to.
    #[must_use]
    pub fn digest(&self) -> &Digest {
        &self.digest
    }

    /// Its length.
    #[must_use]
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether it is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

fn hash_file(file: &impl FsFile, algorithm: Algorithm) -> Result<(Digest, u64), Error> {
    let mut verifier = Verifier::new(algorithm);
    let mut buf = vec![0; CHUNK];
    let mut pos = 0;
    loop {
        let got = file.read_at(&mut buf, pos)?;
        if got == 0 {
            break;
        }
        verifier.update(buf.get(..got).unwrap_or_default());
        pos += got as u64;
    }
    Ok((verifier.finish(), pos))
}

fn copy_hashing(
    mut source: impl Read,
    file: &impl FsFile,
    algorithm: Algorithm,
    max: Option<u64>,
) -> Result<(Digest, u64), Error> {
    let mut verifier = Verifier::new(algorithm);
    let mut buf = vec![0; CHUNK];
    let mut pos = 0u64;
    loop {
        let got = match source.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        let chunk = buf.get(..got).unwrap_or_default();
        let end = pos.saturating_add(got as u64);
        if let Some(max) = max.filter(|max| end > *max) {
            return Err(Error::TooLarge {
                what: "blob",
                len: end,
                max,
            });
        }
        verifier.update(chunk);
        file.write_all_at(chunk, pos)?;
        pos = end;
    }
    Ok((verifier.finish(), pos))
}
