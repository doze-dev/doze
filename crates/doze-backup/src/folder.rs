//! A folder of this machine as a tar, and back. The entries are under `data/`, whatever the folder is called here.
//!
//! What is left out of one: sockets, pipes and devices, which are nothing without the program that made them. What is not
//! taken from one: a link that leads out of the folder, for the file may be somebody else's.

use std::fs::{self, FileType};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use tar::EntryType;

/// The name everything is under, and the name of the part.
pub(crate) const TOP: &str = "data";

/// All of `folder`, written to `to`.
pub(crate) fn pack(folder: &Path, to: &mut dyn Write) -> io::Result<()> {
    let mut tar = tar::Builder::new(to);
    tar.follow_symlinks(false);
    let mut left = vec![PathBuf::new()];
    while let Some(at) = left.pop() {
        let here = folder.join(&at);
        let named = Path::new(TOP).join(&at);
        let kind = fs::symlink_metadata(&here)?.file_type();
        if kind.is_dir() {
            tar.append_dir(&named, &here)?;
            let mut inside: Vec<PathBuf> = fs::read_dir(&here)?
                .map(|e| e.map(|e| at.join(e.file_name())))
                .collect::<io::Result<_>>()?;
            // The last is taken first.
            doze_order::Order::order_by(inside.as_mut_slice(), |a, b| b.cmp(a));
            left.extend(inside);
        } else if copied(kind) {
            tar.append_path_with_name(&here, &named)?;
        }
    }
    tar.into_inner()?.flush()
}

fn copied(kind: FileType) -> bool {
    kind.is_file() || kind.is_symlink()
}

/// Whether there is anything to copy in `folder`, and the bytes of its files.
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

/// `tar` unpacked into the empty folder `into`, which then has a `data`; the links that were left out.
pub(crate) fn unpack(tar: impl Read, into: &Path) -> io::Result<Vec<PathBuf>> {
    let mut tar = tar::Archive::new(tar);
    // Without the set-user bits; whose a file was on the other machine means nothing here.
    tar.set_preserve_permissions(false);
    let (mut folders, mut out) = (Vec::new(), Vec::new());
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if !path.starts_with(TOP) {
            return Err(refused(&path));
        }
        let kind = entry.header().entry_type();
        if kind == EntryType::Directory {
            fs::create_dir_all(into.join(inside(&path)?))?;
            folders.push(entry);
            continue;
        }
        if kind == EntryType::Symlink {
            let to = entry.link_name()?.unwrap_or_default().into_owned();
            if leads_out(&path, &to) {
                out.push(path);
                continue;
            }
        }
        let known = kind.is_file()
            || matches!(
                kind,
                EntryType::Symlink | EntryType::Link | EntryType::GNUSparse
            );
        if known && !entry.unpack_in(into)? {
            return Err(refused(&path));
        }
    }
    // Their rights and times last: one may not be written to.
    for mut folder in folders.into_iter().rev() {
        folder.unpack_in(into)?;
    }
    // Nothing at all but the name is as good.
    fs::create_dir_all(into.join(TOP))?;
    Ok(out)
}

fn refused(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{} leads out of its folder", doze_os::fs::shown(path)),
    )
}

/// `path`, when it goes only down.
fn inside(path: &Path) -> io::Result<&Path> {
    let down = |c: Component| matches!(c, Component::Normal(_) | Component::CurDir);
    match path.components().all(down) {
        true => Ok(path),
        false => Err(refused(path)),
    }
}

/// Whether the link at `path` to `to` leads out of `data/`.
fn leads_out(path: &Path, to: &Path) -> bool {
    // How deep the folder of the link is under `data/`.
    let mut deep = path.components().count().saturating_sub(2);
    for c in to.components() {
        match c {
            Component::Normal(_) => deep += 1,
            Component::CurDir => {}
            Component::ParentDir if deep > 0 => deep -= 1,
            _ => return true,
        }
    }
    false
}

#[cfg(all(test, unix))]
#[path = "folder_tests.rs"]
mod tests;
