//! A folder of this machine as a tar, and back. The entries are under `data/`, whatever the folder is called here.
//!
//! What is left out of one: sockets, pipes and devices, which are nothing without the program that made them, and
//! extended attributes. A file with several names is one file with several names again. What is not taken from one: a link
//! that leads out of the folder, for the file may be somebody else's.

use crate::links::Links;
use crate::walk::{Seen, Walk};
use std::collections::BTreeMap;
use std::fs::{self, FileType, Metadata};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use tar::EntryType;

/// The name everything is under, and the name of the part.
pub(crate) const TOP: &str = "data";

/// All of `folder`, written to `to`. The folder may itself be a link to where it is.
pub(crate) fn pack(folder: &Path, to: &mut dyn Write) -> io::Result<()> {
    let folder = fs::canonicalize(folder)?;
    let walk = Walk::new();
    let mut tar = tar::Builder::new(Seen { to, walk });
    tar.follow_symlinks(false);
    // The first name of each file that has several.
    let mut first: BTreeMap<(u64, u64), PathBuf> = BTreeMap::new();
    let mut left = vec![PathBuf::new()];
    while let Some(at) = left.pop() {
        let here = folder.join(&at);
        let named = Path::new(TOP).join(&at);
        let meta = fs::symlink_metadata(&here)?;
        if meta.is_dir() {
            tar.append_dir(&named, &here)?;
            let mut inside: Vec<PathBuf> = fs::read_dir(&here)?
                .map(|e| e.map(|e| at.join(e.file_name())))
                .collect::<io::Result<_>>()?;
            // The last is taken first.
            doze_order::Order::order_by(inside.as_mut_slice(), |a, b| b.cmp(a));
            left.extend(inside);
            continue;
        }
        if !copied(meta.file_type()) {
            continue;
        }
        let several = several_names(&meta);
        if let Some(before) = several.and_then(|file| first.get(&file)) {
            let mut h = tar::Header::new_gnu();
            h.set_metadata(&meta);
            h.set_entry_type(EntryType::Link);
            h.set_size(0);
            tar.append_link(&mut h, &named, before)?;
            continue;
        }
        first.extend(several.map(|file| (file, named.clone())));
        tar.append_path_with_name(&here, &named)?;
    }
    let mut seen = tar.into_inner()?;
    // A file that grew or shrank while it was read leaves no whole tar.
    seen.walk.ends()?;
    seen.flush()
}

/// Which file it is, when it has more names than this one.
#[cfg(unix)]
fn several_names(meta: &Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    (meta.is_file() && meta.nlink() > 1).then(|| (meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn several_names(_: &Metadata) -> Option<(u64, u64)> {
    None
}

fn copied(kind: FileType) -> bool {
    kind.is_file() || kind.is_symlink()
}

/// Whether there is anything to copy in `folder`, and the bytes of its files, each once.
pub(crate) fn measure(folder: &Path) -> io::Result<(bool, u64)> {
    let (mut any, mut bytes) = (false, 0);
    let mut left = vec![folder.to_path_buf()];
    while let Some(at) = left.pop() {
        let all = match fs::read_dir(&at) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((false, 0)),
            all => all?,
        };
        for e in all {
            let e = e?;
            let kind = e.file_type()?;
            if kind.is_dir() {
                any = true;
                left.push(e.path());
            } else if copied(kind) {
                any = true;
                bytes += e.metadata()?.len();
            }
        }
    }
    Ok((any, bytes))
}

/// Something of a tar that was not unpacked, and why.
pub(crate) type LeftOut = (PathBuf, &'static str);

/// `tar` unpacked into the empty folder `into`, which then has a `data`; the links that were left out.
///
/// The links are made when all else is there, so nothing is ever written through one.
pub(crate) fn unpack(tar: impl Read, into: &Path) -> io::Result<Vec<LeftOut>> {
    let mut tar = tar::Archive::new(tar);
    // Without the set-user bits; whose a file was on the other machine means nothing here.
    tar.set_preserve_permissions(false);
    let (mut folders, mut links) = (Vec::new(), Links::default());
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = inside(&entry.path()?)?;
        let kind = entry.header().entry_type();
        match kind {
            EntryType::Directory => {
                doze_os::fs::create_private(&into.join(&path))?;
                folders.push(entry);
                continue;
            }
            EntryType::Symlink => {
                let to = entry.link_name()?.unwrap_or_default().into_owned();
                links.add(path, to);
                continue;
            }
            EntryType::Link => {
                inside(&entry.link_name()?.unwrap_or_default())?;
            }
            kind if !kind.is_file() && kind != EntryType::GNUSparse => continue,
            _ => {}
        }
        if !entry.unpack_in(into)? {
            return Err(refused(&path));
        }
    }
    let out = links.make(into)?;
    // Their rights and times last: one may not be written to.
    for mut folder in folders.into_iter().rev() {
        folder.unpack_in(into)?;
    }
    // Its entries end at the first thing that looks like the end; whether it is one shows by what comes to be read after.
    io::copy(&mut tar.into_inner(), &mut io::sink())?;
    // Nothing at all but the name is as good.
    doze_os::fs::create_private(&into.join(TOP))?;
    Ok(out)
}

pub(crate) fn refused(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{} leads out of its folder", doze_os::fs::shown(path)),
    )
}

/// `path` without what leads nowhere, when it goes only down from `data/`.
fn inside(path: &Path) -> io::Result<PathBuf> {
    let mut plain = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(name) => plain.push(name),
            Component::CurDir => {}
            _ => return Err(refused(path)),
        }
    }
    match plain.starts_with(TOP) {
        true => Ok(plain),
        false => Err(refused(path)),
    }
}

#[cfg(all(test, unix))]
#[path = "folder_tests.rs"]
mod tests;
