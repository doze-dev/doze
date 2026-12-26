//! The backups in a doze home (`doze backup`): a person's data, each told by its own manifest and not by its name. And what
//! a backup or a restore that is not done still needs: nothing is taken off beside it.

use super::daemons::Unplaced;
use super::files::names_in;
use doze_backup::opened::Opened;
use doze_backup::{note, shelf};
use doze_os::fs::shown;
use std::path::{Path, PathBuf};

/// The folder, in the home.
pub(super) const FOLDER: &str = "backups";

/// One that reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Backup {
    pub(crate) at: PathBuf,
    /// The project's stack.
    pub(crate) stack: String,
    pub(crate) bytes: u64,
    /// It is what a restore replaced.
    pub(crate) before_restore: bool,
}

/// All in `home`, by project. A folder of a project that is a link is not looked through.
pub(super) fn look(home: &Path) -> Vec<Backup> {
    let mut all = Vec::new();
    for dir in names_in(&home.join(FOLDER)) {
        if super::files::is_link(&dir) {
            continue;
        }
        let stack = dir.file_name().unwrap_or_default().to_string_lossy();
        for at in names_in(&dir) {
            let file = std::fs::symlink_metadata(&at).ok().filter(|m| m.is_file());
            let tar = at.extension().is_some_and(|x| x == "tar");
            let (Some(file), true) = (file, tar) else {
                continue;
            };
            if let Ok(o) = Opened::at(&at) {
                all.push(Backup {
                    stack: stack.clone().into_owned(),
                    bytes: file.len(),
                    before_restore: o.manifest.before_restore,
                    at,
                });
            }
        }
    }
    all
}

/// Whether `at` is where a backup is: `backups/<stack>/<name>.tar`.
pub(super) fn is_file_of_one(home: &Path, at: &Path) -> bool {
    let shelf = at.ancestors().nth(2);
    shelf == Some(&home.join(FOLDER)) && at.extension().is_some_and(|x| x == "tar")
}

/// How many of which projects: `2 of shop, 1 of blog`.
pub(super) fn counted(all: &[Backup]) -> String {
    let of: Vec<String> = all
        .chunk_by(|a, b| a.stack == b.stack)
        .map(|its| {
            let stack = its.first().map_or("", |b| b.stack.as_str());
            let said = format!("{} of {stack}", its.len());
            match its.iter().filter(|b| b.before_restore).count() {
                0 => said,
                n => format!("{said} ({n} from before a restore)"),
            }
        })
        .collect();
    of.join(", ")
}

/// Each backup and restore of the doze home `home` that is not done. A restore that was cut short is put right by the engine
/// and by the project's own file, so it is the person's to finish, and never thrown away.
pub(super) fn not_done(home: &Path) -> Vec<Unplaced> {
    let mut out: Vec<Unplaced> = Vec::new();
    for (at, read) in note::all(home) {
        match read {
            Ok(n) if n.placed => {}
            Ok(n) => out.push(restore(home, &at, &n)),
            // A file of somebody's own, by its name.
            Err(_) if at.extension().is_some() && !note::is_name(&at) => {}
            Err(why) => out.push(Unplaced {
                who: format!(
                    "{} says which data a restore was replacing, and it does not read ({why})",
                    shown(&at)
                ),
                fix: "delete that file once you know that no data of yours is half replaced"
                    .to_owned(),
            }),
        }
    }
    if out.is_empty() {
        let mut of: Vec<String> = shelf::at_work(home);
        of.iter_mut().for_each(|stack| stack.insert_str(0, " of "));
        // One whose file goes elsewhere (`--to`), or is not begun yet.
        match doze_os::copying::is_free(home) {
            Ok(false) if of.is_empty() => of.push(String::new()),
            Err(e) => out.push(Unplaced {
                who: format!(
                    "whether a backup is under way cannot be told from {}: {e}",
                    shown(&home.join("locks"))
                ),
                fix: "put that right".to_owned(),
            }),
            Ok(_) => {}
        }
        out.extend(of.into_iter().map(|of| Unplaced {
            who: format!("a backup or a restore{of} is under way"),
            fix: "wait until it is done".to_owned(),
        }));
    }
    out
}

fn restore(home: &Path, at: &Path, n: &note::Note) -> Unplaced {
    let (blocks, project) = (n.blocks(), shown(&n.project));
    let of = format!("a restore of {} in {project}", blocks.join(", "));
    if let Some(who) = note::busy(home, |other| other == n) {
        return Unplaced {
            who: format!("{of} is under way"),
            fix: who,
        };
    }
    let reset = format!("doze reset {}", blocks.join(" "));
    let fix = match &n.kept {
        Some(kept) if !n.project.is_dir() => format!(
            "that folder is gone: the old data is in {}; keep that file, and delete {}",
            shown(kept),
            shown(at)
        ),
        None if !n.project.is_dir() => format!("that folder is gone: delete {}", shown(at)),
        Some(_) => {
            format!("run doze restore --undo in that folder, or {reset} when it cannot be put back")
        }
        None => format!("run doze restore --from <backup> in that folder, or {reset}"),
    };
    let left = match &n.kept {
        Some(_) => "its old data is not put back yet",
        None => "its data is half replaced",
    };
    Unplaced {
        who: format!("{of} was stopped halfway, and {left}"),
        fix,
    }
}
