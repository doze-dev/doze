//! A project whose folder was moved or renamed: its state folder is named after where doze.hcl is, so what it kept under
//! the old name (`$DATA`, logs, the modules' data) is still there, and the project starts empty beside it. Nothing is
//! moved here: this only finds the old one, so that a person is told.

use crate::Project;
use std::path::Path;

/// The project that `name`, whose state is in `dir`, seems to be, from before its folder moved: one of the same name
/// under `home`, used most recently, whose own folder is gone. `None` once the project ran where it is now.
pub fn left_behind(home: &Path, dir: &Path, name: &str) -> Option<Project> {
    let ran_here = crate::load(dir).is_ok_and(|p| p.is_some_and(|p| p.last_up.is_some()));
    if ran_here || name.is_empty() {
        return None;
    }
    crate::list(home)
        .into_iter()
        .find(|p| p.dir() != dir && p.name == name && p.last_up.is_some() && gone(&p.config))
}

/// Whether the folder that `config` is in is gone. One that cannot be looked at (a disk that is not connected) may be
/// there, but nothing there says so either: it is said as not found, never as deleted.
fn gone(config: &str) -> bool {
    let path = Path::new(config);
    path.is_absolute() && !path.exists() && path.parent().is_some_and(|dir| !dir.exists())
}
