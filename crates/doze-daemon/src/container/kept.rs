//! The unnamed volumes of a container that is made again: an image's `VOLUME` that the block names no volume for. The
//! engine would give the new container empty ones and leave the old ones to nobody, and for many a database that is all
//! its data. So the new one mounts them where the old one did, as Compose does.
//!
//! Only the old container says which they are, and it has to go before the new one can have its name. So they are written
//! down beside the block's data before it goes, until a container mounts them. One in whose place the block mounts
//! something itself now stays on the note: with the old settings back it is mounted again. A container that is deleted
//! leaves its own there for the next one. A reset reads the note too, and deletes them.
//!
//! Each is noted with the container it is of. A stack with another name has other containers, in the same state folder: those
//! of the old name keep what is theirs, and get it back with the name.

use super::last::is_anothers;
use super::request::Want;
use doze_containers_proto::control::{ContainerView, VolumeView};
use doze_runspec::Mount;
use std::path::Path;

/// The key of a volume's container, beside what an older doze reads of it.
const OF: &str = "container";

/// One that is written down.
#[derive(Debug, Clone)]
struct Noted {
    mount: Mount,
    /// The container it is of; empty: of a doze that did not write it down.
    of: String,
}

impl Noted {
    fn is_of(&self, container: &str) -> bool {
        self.of.is_empty() || self.of == container
    }

    fn read(v: serde_json::Value) -> serde_json::Result<Noted> {
        let of = v
            .as_object()
            .and_then(|o| o.values().next()?.get(OF)?.as_str());
        Ok(Noted {
            of: of.unwrap_or_default().to_owned(),
            mount: serde_json::from_value(v)?,
        })
    }

    fn json(&self) -> serde_json::Result<serde_json::Value> {
        let mut v = serde_json::to_value(&self.mount)?;
        let its = v
            .as_object_mut()
            .and_then(|o| o.values_mut().next()?.as_object_mut());
        if let Some(its) = its.filter(|_| !self.of.is_empty()) {
            its.insert(OF.to_owned(), self.of.clone().into());
        }
        Ok(v)
    }
}

/// The file, in the block's state folder.
pub(crate) const FILE: &str = "kept-volumes.json";

/// Where it is in the container.
pub(super) fn at(m: &Mount) -> &str {
    m.target().trim_end_matches('/')
}

/// Whether the block mounts nothing itself where `m` is.
pub(super) fn is_free(m: &Mount, want: &Want) -> bool {
    !want.request.mounts.iter().any(|w| at(w) == at(m))
}

/// Every unnamed volume of the container of `want` that `all` still has: those of `old`, which is it, then those written down
/// in `dir`.
///
/// # Errors
/// What is written cannot be read: whose data would be left behind is not known.
pub(super) fn known(
    dir: &Path,
    want: &Want,
    old: Option<&ContainerView>,
    all: &[VolumeView],
) -> Result<Vec<Mount>, String> {
    let its = old.into_iter().flat_map(|v| v.request.mounts.clone());
    let mut out: Vec<Mount> = Vec::new();
    for m in its.chain(noted(dir, want, all)?) {
        if unnamed(&m, all) && !mounted(&m, &out) {
            out.push(m);
        }
    }
    Ok(out)
}

/// Of the `known`, what the new container of `want` takes over: the first for each place where the block mounts nothing
/// itself; and those that stay on the note.
pub(super) fn taken(known: Vec<Mount>, want: &Want) -> (Vec<Mount>, Vec<Mount>) {
    let mut places = std::collections::BTreeSet::new();
    known
        .into_iter()
        .partition(|m| is_free(m, want) && places.insert(at(m).to_owned()))
}

/// The container `v` is there, and says itself which it mounts. A note that does not read may name others that hold data: it
/// is set aside, and said.
pub(super) fn settle(dir: &Path, v: &ContainerView) -> Result<(), String> {
    let Ok(mut all) = written(dir) else {
        return set_aside(&dir.join(FILE));
    };
    let had = all.len();
    all.retain(|n| !mounted(&n.mount, &v.request.mounts));
    if all.len() == had {
        return Ok(());
    }
    put(dir, &all)
}

/// Moves the note `file`, which does not read, out of the way of the next one, for a person to look at.
pub(super) fn set_aside(file: &Path) -> Result<(), String> {
    let note = file.file_name().unwrap_or_default().to_string_lossy();
    let name = |n: u32| match n {
        1 => file.with_file_name(format!("{note}.bad")),
        n => file.with_file_name(format!("{note}.bad-{n}")),
    };
    let free = (1..=99).map(name).find(|to| !to.exists());
    let to = free.unwrap_or_else(|| name(100));
    std::fs::rename(file, &to).map_err(|e| format!("{}: {e}", file.display()))?;
    crate::say::say(format_args!(
        "{} does not read, and may name volumes with data in them: it is kept as {}",
        file.display(),
        to.display()
    ));
    Ok(())
}

/// Whether the volume of `m` is one of `all`.
fn mounted(m: &Mount, all: &[Mount]) -> bool {
    named(std::slice::from_ref(m)).any(|n| named(all).any(|o| o == n))
}

/// The names of those of `container` written down in `dir`.
///
/// # Errors
/// As [`known`]'s.
pub(super) fn names(dir: &Path, container: &str) -> Result<Vec<String>, String> {
    let mut all = written(dir)?;
    all.retain(|n| n.is_of(container));
    let all: Vec<Mount> = all.into_iter().map(|n| n.mount).collect();
    Ok(named(&all).map(str::to_owned).collect())
}

/// Writes them down in `dir` as all that is known of `container`'s, on the disk once this answers. Those of another stay, and
/// those that do not say whose they are, but for the ones it has `taken`.
pub(super) fn write(
    dir: &Path,
    container: &str,
    kept: &[Mount],
    taken: &[Mount],
) -> Result<(), String> {
    let mut all = written(dir)?;
    all.retain(|n| {
        !n.is_of(container)
            || (n.of.is_empty() && ![kept, taken].iter().any(|its| mounted(&n.mount, its)))
    });
    all.extend(kept.iter().map(|m| Noted {
        mount: m.clone(),
        of: container.to_owned(),
    }));
    put(dir, &all)
}

/// Writes `mounts` down in `dir` beside what is there, as `container`'s.
pub(super) fn add(dir: &Path, container: &str, mounts: &[Mount]) -> Result<(), String> {
    let mut all = written(dir)?;
    let had = all.len();
    for m in mounts {
        if !all
            .iter()
            .any(|n| mounted(m, std::slice::from_ref(&n.mount)))
        {
            all.push(Noted {
                mount: m.clone(),
                of: container.to_owned(),
            });
        }
    }
    if all.len() == had {
        Ok(())
    } else {
        put(dir, &all)
    }
}

/// Writes what is noted in `other` down in `dir` too, each as it is there.
pub(super) fn join(dir: &Path, other: &Path) -> Result<(), String> {
    let mut all = written(dir)?;
    let had = all.len();
    for n in written(other)? {
        if !all
            .iter()
            .any(|o| mounted(&n.mount, std::slice::from_ref(&o.mount)))
        {
            all.push(n);
        }
    }
    if all.len() == had {
        Ok(())
    } else {
        put(dir, &all)
    }
}

fn put(dir: &Path, all: &[Noted]) -> Result<(), String> {
    if all.is_empty() {
        return forget(dir);
    }
    let file = dir.join(FILE);
    let write = || {
        doze_os::fs::create_private(dir)?;
        let all = all
            .iter()
            .map(Noted::json)
            .collect::<serde_json::Result<Vec<_>>>()?;
        let text = serde_json::to_vec(&all)?;
        doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, &file, &text)
    };
    write().map_err(|e| format!("{} could not be written first ({e})", file.display()))
}

fn forget(dir: &Path) -> Result<(), String> {
    let file = dir.join(FILE);
    match std::fs::remove_file(&file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", file.display()))
        }
        _ => Ok(()),
    }
}

/// The name of each volume that `mounts` mounts.
pub(super) fn named(mounts: &[Mount]) -> impl Iterator<Item = &str> {
    mounts.iter().filter_map(|m| match m {
        Mount::Volume { name, .. } => name.as_deref(),
        _ => None,
    })
}

pub(super) fn unnamed(m: &Mount, all: &[VolumeView]) -> bool {
    let Mount::Volume { name: Some(n), .. } = m else {
        return false;
    };
    all.iter().any(|v| v.anonymous && v.name == *n)
}

/// Those of the container of `want` written down in `dir`, whether they are there or not. One that does not say whose it is
/// is not, when `all` says that it is another's.
///
/// # Errors
/// As [`known`]'s.
pub(super) fn noted(dir: &Path, want: &Want, all: &[VolumeView]) -> Result<Vec<Mount>, String> {
    let its = |n: &Noted| match n.of.is_empty() {
        true => !is_anothers(&n.mount, want, all),
        false => n.of == want.container,
    };
    let noted = written(dir)?.into_iter().filter(its);
    Ok(noted.map(|n| n.mount).collect())
}

fn written(dir: &Path) -> Result<Vec<Noted>, String> {
    let file = dir.join(FILE);
    let text = match std::fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        text => text.map_err(|e| format!("{}: {e}", file.display()))?,
    };
    let all: serde_json::Result<Vec<serde_json::Value>> = serde_json::from_slice(&text);
    all.and_then(|all| all.into_iter().map(Noted::read).collect())
        .map_err(|e| format!("{}: {e}", file.display()))
}
