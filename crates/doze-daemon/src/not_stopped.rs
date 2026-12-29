//! What a daemon could not stop before it ended, because the containers engine did not answer or refused: written down in
//! its run folder (`doze.not-stopped`) for whoever stops the stack next ([`crate::left_running`]). That one finds most of
//! it in doze.hcl; this names the ones that doze.hcl does not name any more, or all of them while it does not load.
//!
//! The first line is where the engine answers. Each one after it is a container, `id <its id> <its name>`, or all that a
//! module instance started, `owner <the label they have>`.

use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "doze.not-stopped";

/// What may run on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MayRun {
    /// A container of doze.hcl. Another that has its name by now has another id, and is not meant.
    Container { name: String, id: String },
    /// Those that a module instance started.
    Of(String),
}

impl MayRun {
    fn read(line: &str) -> Option<MayRun> {
        match line.split_once(' ')? {
            ("owner", owner) => Some(MayRun::Of(owner.to_owned())),
            ("id", more) => {
                let (id, name) = more.split_once(' ')?;
                let (name, id) = (name.to_owned(), id.to_owned());
                Some(MayRun::Container { name, id })
            }
            _ => None,
        }
    }

    fn line(&self) -> String {
        match self {
            MayRun::Container { name, id } => format!("id {id} {name}\n"),
            MayRun::Of(owner) => format!("owner {owner}\n"),
        }
    }

    /// As a person is told of it.
    pub(crate) fn name(&self) -> String {
        match self {
            MayRun::Container { name, .. } => name.clone(),
            MayRun::Of(owner) => format!("the containers of {owner}"),
        }
    }
}

/// What the last daemons of the run folder `run` could not stop, and where their engine answers.
pub(crate) fn read(run: &Path) -> Option<(PathBuf, Vec<MayRun>)> {
    let said = std::fs::read_to_string(run.join(FILE)).ok()?;
    let mut lines = said.lines();
    let socket = PathBuf::from(lines.next()?);
    let all: Vec<MayRun> = lines.filter_map(MayRun::read).collect();
    (!all.is_empty()).then_some((socket, all))
}

/// The names of what is written down.
pub(crate) fn names(run: &Path) -> Vec<String> {
    let all = read(run).map(|(_, all)| all).unwrap_or_default();
    all.iter().map(MayRun::name).collect()
}

/// Writes down `left` of what a daemon had, `mine` by [`MayRun::name`]. What an earlier one left stays, unless this one had
/// it too.
pub(crate) fn note(
    run: &Path,
    socket: &Path,
    mine: &[String],
    left: Vec<MayRun>,
) -> io::Result<()> {
    let before = read(run).map(|(_, all)| all).unwrap_or_default();
    let mut all: Vec<MayRun> = before
        .into_iter()
        .filter(|c| !mine.contains(&c.name()))
        .collect();
    all.extend(left);
    if all.is_empty() {
        return forget(run);
    }
    let mut text = format!("{}\n", socket.display());
    for c in all {
        text.push_str(&c.line());
    }
    doze_os::fs::write_private(&run.join(FILE), text.as_bytes())
}

/// All of it is stopped.
pub(crate) fn forget(run: &Path) -> io::Result<()> {
    match std::fs::remove_file(run.join(FILE)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_was_not_stopped_is_kept_until_it_is() {
        let dir = std::env::temp_dir().join(format!("dz-not-stopped-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let of = |name: &str| match name.strip_prefix("the containers of ") {
            Some(owner) => MayRun::Of(owner.into()),
            None => MayRun::Container {
                name: name.into(),
                id: format!("id-of-{name}"),
            },
        };
        let mine = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let socket = Path::new("/run/a folder/engine.sock");
        assert_eq!(read(&dir), None);
        let its = "the containers of shop/aws";
        let left = ["db", "web", its].map(of).to_vec();
        note(&dir, socket, &mine(&["db", "web", its]), left).unwrap();
        // The next one has only web, and stops it.
        note(&dir, socket, &mine(&["web"]), Vec::new()).unwrap();
        assert_eq!(
            read(&dir),
            Some((socket.to_owned(), ["db", its].map(of).to_vec()))
        );
        assert_eq!(names(&dir), ["db", its]);
        note(&dir, socket, &mine(&["db", its]), Vec::new()).unwrap();
        assert_eq!(read(&dir), None);
        forget(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
