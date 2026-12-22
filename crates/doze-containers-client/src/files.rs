//! A container's files as a person browses them (`container.files`, `container.read`): the calls, how their
//! refusals are told apart, and a whole file saved to this machine piece by piece.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use doze_containers_proto::files::FileChunk;
pub use doze_containers_proto::files::{ASLEEP, LIST_MOST, READ_MOST};
use doze_containers_proto::{ErrorCode, Fault};

/// Whether `fault` is an engine's refusal of an op it does not know: an engine built before the op. Such an
/// engine cannot read the request at all and says so as `invalid`, naming the unknown op.
#[must_use]
pub fn unknown_op(fault: &Fault) -> bool {
    fault.code == ErrorCode::Invalid && fault.message.contains("unknown variant")
}

/// Whether `fault` is the refusal of a request that would have had to wake the VM and did not carry `wake`.
#[must_use]
pub fn asleep(fault: &Fault) -> bool {
    fault.code == ErrorCode::Conflict && fault.message.starts_with(ASLEEP)
}

/// Why a file was not saved. Nothing is left behind in any case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSaved {
    /// The engine refused a read.
    Engine(Fault),
    /// The file's size or time changed between two pieces: a copy of it would be neither the old nor the new.
    Changed,
    /// The folder or the copy refused, in the system's words.
    Disk(String),
}

/// A copy that was saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// The name it was saved under: the file's own, or that with a number when it was taken.
    pub name: String,
    /// Whether a number was added, because a file of its own name was there already.
    pub renamed: bool,
    /// Its size in bytes.
    pub size: u64,
}

/// `name`, then `name (2)`, `name (3)`, …, the number before the extension (`app (2).log`).
fn candidate(name: &str, n: u32) -> String {
    if n < 2 {
        return name.to_owned();
    }
    match name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()) {
        Some((stem, ext)) => format!("{stem} ({n}).{ext}"),
        None => format!("{name} ({n})"),
    }
}

/// A new file in `dir` for `name`, never over one that is there; whether a number had to be added.
fn create_new(dir: &Path, name: &str) -> Result<(PathBuf, std::fs::File, bool), String> {
    for n in 1..1000 {
        let path = dir.join(candidate(name, n));
        let mut open = std::fs::OpenOptions::new();
        match open.write(true).create_new(true).open(&path) {
            Ok(f) => return Ok((path, f, n > 1)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err(format!("{} holds too many copies of {name}", dir.display()))
}

/// Saves the file whose parts `read(offset)` gives into `dir` under `name` (a number added when that is taken,
/// never over a file that is there), part by part. A file that changes between parts (size or time) is not saved:
/// the partial copy goes.
///
/// # Errors
/// The engine's refusal, the file changing, or the folder refusing the copy; nothing is left behind.
pub fn save(
    dir: &Path,
    name: &str,
    mut read: impl FnMut(u64) -> Result<FileChunk, Fault>,
) -> Result<Saved, NotSaved> {
    let first = read(0).map_err(NotSaved::Engine)?;
    let (path, mut file, renamed) = create_new(dir, name).map_err(NotSaved::Disk)?;
    let disk = |e: std::io::Error| NotSaved::Disk(e.to_string());
    let written = (|| {
        let stamp = |c: &FileChunk| (c.size, c.mtime_secs, c.mtime_nanos);
        let mut chunk = first.clone();
        let mut at = 0u64;
        loop {
            if stamp(&chunk) != stamp(&first) {
                return Err(NotSaved::Changed);
            }
            file.write_all(&chunk.bytes).map_err(disk)?;
            at += chunk.bytes.len() as u64;
            if chunk.bytes.is_empty() || at >= first.size {
                return Ok(at);
            }
            chunk = read(at).map_err(NotSaved::Engine)?;
        }
    })();
    match written.and_then(|n| file.sync_all().map(|()| n).map_err(disk)) {
        Ok(size) => {
            let shown = path.file_name();
            let name = shown.map_or_else(|| name.to_owned(), |f| f.to_string_lossy().into_owned());
            Ok(Saved {
                name,
                renamed,
                size,
            })
        }
        Err(why) => {
            let _ = std::fs::remove_file(&path);
            Err(why)
        }
    }
}

#[cfg(unix)]
mod calls {
    use doze_containers_proto::control::{Answer, Op};
    use doze_containers_proto::files::{DirListing, FileChunk};
    use doze_containers_proto::{ErrorCode, Fault};

    use crate::Client;

    fn unexpected(op: &str, answer: &Answer) -> Fault {
        Fault::new(
            ErrorCode::Protocol,
            format!("the engine answered {op} with {answer:?}"),
        )
    }

    impl Client {
        /// `container.files`: the entries of the directory `path` of `container`. Wakes nothing unless `wake`.
        ///
        /// # Errors
        /// The engine's refusal: [`super::asleep`] while the VM sleeps, [`super::unknown_op`] from an engine
        /// built before the op, `not-found` for a path that is not there, `invalid` for one that is no directory.
        pub fn files(
            &mut self,
            container: &str,
            path: &str,
            wake: bool,
        ) -> Result<DirListing, Fault> {
            let op = Op::ContainerFiles {
                container: container.to_owned(),
                path: path.to_owned(),
                most: None,
                wake,
            };
            match self.call(op)? {
                Answer::Files(listing) => Ok(listing),
                other => Err(unexpected("container.files", &other)),
            }
        }

        /// `container.read`: `length` bytes of the regular file `path` of `container` from `offset` (at most
        /// [`doze_containers_proto::files::READ_MOST`]). Wakes nothing unless `wake`.
        ///
        /// # Errors
        /// As [`Client::files`]; `invalid` for anything that is not a regular file.
        pub fn read(
            &mut self,
            container: &str,
            path: &str,
            (offset, length): (u64, u32),
            wake: bool,
        ) -> Result<FileChunk, Fault> {
            let op = Op::ContainerRead {
                container: container.to_owned(),
                path: path.to_owned(),
                offset,
                length,
                wake,
            };
            match self.call(op)? {
                Answer::Chunk(chunk) => Ok(chunk),
                other => Err(unexpected("container.read", &other)),
            }
        }
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
