//! The container a block had last: written down as soon as it is made, and again whenever a start finds it. A container
//! can go without the daemon (`docker rm`, `doze containers rm`, the app), and it alone says which unnamed volumes hold
//! the block's data: without this note the next one would get empty ones, and nobody would say so.
//!
//! | The container | Its unnamed volumes | The next one |
//! |---------------|---------------------|--------------|
//! | is there      | are its own to say  | takes them over (`kept.rs`) |
//! | went          | are there           | takes over those noted here |
//! | went          | are not noted, and one says that it was made for this block and this place ([`labels::PATH`]) | takes that one over |
//! | went          | the same, and there are several for one place | is not made: which of them has the data is a person's to say |
//! | went          | one that it ran on is gone too | is not made until a person says that it may start empty |

use super::first_start::FirstStart;
use super::kept::{at, is_free, named, unnamed};
use super::made_for::{Elses, Made};
use super::request::Want;
use doze_containers_proto::control::{ContainerView, VolumeView};
use doze_containers_proto::labels;
use doze_runspec::Mount;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The file, in the block's state folder.
pub(crate) const FILE: &str = "last-container.json";

/// What is noted of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Last {
    pub(super) id: String,
    /// Its name, which has the stack's: with another one it was another container, whose data stays its own. Empty: of a
    /// doze that did not write it down.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) container: String,
    /// Something was written by it, as far as is known: it was started.
    #[serde(default)]
    pub(super) ran: bool,
    /// The volumes that doze.hcl does not name.
    #[serde(default)]
    pub(super) mounts: Vec<Mount>,
    /// The image that was last ready on the block's data, in this container or one before it; empty: not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) image: String,
}

impl Last {
    /// It is of the container `name`, as far as is known.
    fn is_of(&self, name: &str) -> bool {
        self.container.is_empty() || self.container == name
    }
}

/// What is noted in `dir`; `None`: nothing.
///
/// # Errors
/// It is there and does not read: that is not "nothing".
pub(super) fn read(dir: &Path) -> Result<Option<Last>, String> {
    let file = dir.join(FILE);
    let text = match std::fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        text => text.map_err(|e| format!("{}: {e}", file.display()))?,
    };
    let last = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Some(last))
}

/// Notes the container `v` of `want`, which is there. It is said when it cannot be: the container runs all the same, and the
/// next start tries again.
pub(super) fn note(dir: &Path, want: &Want, v: &ContainerView, also: &[Mount]) {
    let mut mounts: Vec<Mount> = Vec::new();
    for m in v.request.mounts.iter().chain(also) {
        let its = named(std::slice::from_ref(m)).any(|n| !want.volumes.iter().any(|w| w == n));
        if its && !mounts.contains(m) {
            mounts.push(m.clone());
        }
    }
    let mut was = read(dir).ok().flatten().unwrap_or_default();
    if !was.is_of(&want.container) {
        // The one of the stack's name before: what it held is its own, and there for it when the name is that again.
        let its = if was.ran { was.mounts.as_slice() } else { &[] };
        if let Err(why) = super::kept::add(dir, &was.container, its) {
            crate::say::say(format_args!("container {}: {why}", want.block));
            return;
        }
        was = Last::default();
    }
    let now = Last {
        id: v.id.clone(),
        container: want.container.clone(),
        // Of those it took over, what the one before it wrote is in them.
        ran: v.started_ms.is_some()
            || !also.is_empty()
            || (was.ran && (was.id == v.id || mounts.iter().any(|m| was.mounts.contains(m)))),
        mounts,
        image: was.image.clone(),
    };
    if was != now {
        put(dir, want, &now);
    }
}

/// The container that is noted was ready: what is in the volumes is what its image writes.
pub(super) fn ran(dir: &Path, want: &Want) {
    let Ok(Some(last)) = read(dir) else {
        return;
    };
    if !last.ran || last.image != want.image {
        let image = want.image.clone();
        let now = Last {
            ran: true,
            image,
            ..last
        };
        put(dir, want, &now);
    }
}

fn put(dir: &Path, want: &Want, last: &Last) {
    let file = dir.join(FILE);
    let write = || {
        doze_os::fs::create_private(dir)?;
        let text = serde_json::to_vec(last)?;
        doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, &file, &text)
    };
    if let Err(e) = write() {
        crate::say::say(format_args!(
            "container {}: which volumes it has could not be written down ({}: {e})",
            want.block,
            file.display()
        ));
    }
}

/// The names of the unnamed volumes of `container` noted in `dir`, for a reset. A note that does not read names none.
pub(super) fn names(dir: &Path, container: &str) -> Vec<String> {
    let last = read(dir).ok().flatten().filter(|l| l.is_of(container));
    let last = last.unwrap_or_default();
    named(&last.mounts).map(str::to_owned).collect()
}

/// The block with the state folder `dir` has data of its own, as far as is known: a volume, under any name. One that never
/// ran has none; and one that ran with a doze from before the note may.
pub(crate) fn held_data(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let named = dir.join(super::first_start::FILE).exists();
    named || !matches!(read(dir), Ok(Some(last)) if last.mounts.is_empty())
}

/// The image that was last ready on the data of the block with the state folder `dir`, which is `want` now (`None`:
/// that is not known here); `None`: not known.
pub(crate) fn wrote(dir: &Path, want: Option<&Want>) -> Option<String> {
    if !held_data(dir) {
        return None;
    }
    let of_its = || {
        let last = read(dir).ok().flatten()?;
        let on_it = want.is_none_or(|w| last.is_of(&w.container) && !last.mounts.is_empty());
        (on_it && !last.image.is_empty()).then_some(last.image)
    };
    let volumes = want.map(|w| w.volumes.as_slice());
    FirstStart::in_folder(dir).image(volumes).or_else(of_its)
}

/// The last container is noted, and mounts no volume.
pub(super) fn has_none(dir: &Path) -> bool {
    matches!(read(dir), Ok(Some(last)) if last.mounts.is_empty())
}

/// What the next container finds, when there is none now.
#[derive(Debug, Default)]
pub(super) struct Left {
    /// The unnamed volumes that are there, the one to take for a place first.
    pub(super) there: Vec<Mount>,
    /// Those that held data, are not there, and would be missed.
    pub(super) gone: Vec<Mount>,
    /// More than one was made for the block and one place, and nothing says which it had last.
    pub(super) unclear: Option<(String, Vec<String>)>,
}

/// `all`: every volume the engine has; `kept`: what `kept.rs` has noted. Of notes that do not say whose they are, what
/// another container uses, or says that it was made for another block, is not this one's.
///
/// # Errors
/// What is noted does not read.
pub(super) fn left(
    first: &FirstStart,
    want: &Want,
    all: &[VolumeView],
    kept: Vec<Mount>,
) -> Result<Left, String> {
    let last = read(first.folder())?.filter(|l| l.is_of(&want.container));
    let last = last.unwrap_or_default();
    let others = |m: &Mount| last.container.is_empty() && is_anothers(m, want, all);
    let mut out = Left::default();
    let was = last.mounts.iter().filter(|m| !others(m));
    let was = was.map(|m| (m.clone(), last.ran));
    for (m, held) in was.chain(kept.into_iter().map(|m| (m, true))) {
        if out.there.iter().chain(&out.gone).any(|o| same(o, &m)) {
            continue;
        }
        if unnamed(&m, all) {
            out.there.push(m);
        } else if held && is_free(&m, want) {
            out.gone.push(m);
        }
    }
    let placed = |out: &Left, m: &Mount| out.there.iter().any(|t| at(t) == at(m));
    let missed = std::mem::take(&mut out.gone);
    out.gone = missed.into_iter().filter(|m| !placed(&out, m)).collect();
    labelled(want, all, &mut out);
    Ok(out)
}

/// There is no container of `want` now, and another has the volume of `m`, or it was made for another block.
pub(super) fn is_anothers(m: &Mount, want: &Want, all: &[VolumeView]) -> bool {
    let mut its = all
        .iter()
        .filter(|v| named(std::slice::from_ref(m)).any(|n| n == v.name));
    its.any(|v| {
        !v.used_by.is_empty()
            || matches!(
                want.made(&v.labels),
                Made::Elses(Elses::Stack(..) | Elses::Block(_))
            )
    })
}

/// The same volume.
fn same(a: &Mount, b: &Mount) -> bool {
    named(std::slice::from_ref(a)).eq(named(std::slice::from_ref(b)))
}

/// Those that say themselves that they were made for this block, each for a place of which nothing else is known.
fn labelled(want: &Want, all: &[VolumeView], out: &mut Left) {
    let mut found: Vec<Mount> = Vec::new();
    for v in all.iter().filter(|v| v.anonymous && v.used_by.is_empty()) {
        let (Made::Here, Some(path)) = (want.made(&v.labels), v.labels.get(labels::PATH)) else {
            continue;
        };
        let m = Mount::Volume {
            name: Some(v.name.clone()),
            target: path.clone(),
            read_only: false,
            nocopy: false,
            subpath: None,
        };
        let known = out.there.iter().chain(&out.gone).any(|o| at(o) == at(&m));
        if is_free(&m, want) && !known {
            found.push(m);
        }
    }
    for m in &found {
        let rivals: Vec<Mount> = found.iter().filter(|o| at(o) == at(m)).cloned().collect();
        if rivals.len() > 1 {
            let names = named(&rivals).map(str::to_owned).collect();
            out.unclear = Some((at(m).to_owned(), names));
            return;
        }
    }
    out.there.extend(found);
}

/// Why a container is not made while it is `unclear` which volume has its data.
pub(super) fn which(want: &Want, (path, names): &(String, Vec<String>)) -> String {
    let block = &want.block;
    format!(
        "the containers engine has {} unnamed volumes of {block} for {path} ({}), and doze does not know which of them holds its data. Nothing was started. `docker run --rm -v <volume>:/v alpine ls -l /v` shows what is in one; remove those you do not want (`doze containers volume rm <volume>`), and start again: {block} then has the one that is left",
        names.len(),
        names.join(", ")
    )
}

/// Why nothing starts in the place of data that is `gone`: the volumes, as [`super::engine`] names them.
pub(super) fn missing(want: &Want, gone: &[String]) -> String {
    let (volumes, are, it) = match gone {
        [_] => ("the volume", "is", "it"),
        _ => ("the volumes", "are", "them"),
    };
    // An empty one of its name, made by hand, is a yes for that volume alone.
    let one = match gone {
        [name] if want.volumes.contains(name) => format!(
            "; to begin with this volume empty and keep its others, `doze containers volume create {name}`"
        ),
        _ => String::new(),
    };
    let block = &want.block;
    let empty = match super::request::is_shared(&want.stack) {
        true => format!("doze containers reset {block}"),
        false => format!("doze reset {block}"),
    };
    format!(
        "{volumes} {} held the data of {block} and {are} not in the containers engine any more. Nothing was started, so that {block} does not begin empty unseen. Put {it} back if you can (the engine's data may have been moved or restored, or `doze restore` has a backup); to start {block} empty, run `{empty}`{one}",
        gone.join(", ")
    )
}

#[cfg(all(test, unix))]
#[path = "last_tests.rs"]
mod tests;
