//! The projects that use a shared container: which one asks, and which of them are gone.
//!
//! A project says who it is, over a socket only this user can open: its name, for people, and its folder, which is what
//! tells it from another. It uses a container from its first ask until it says that its doze.hcl has it no more
//! (`share.keep`), or its folder is gone. A folder that cannot be looked at, or is on a disk that is not plugged in, may
//! be there. One that is there with no doze.hcl may have it again on another git branch: it uses what it used until a
//! person who deletes the container lets go of it.

use doze_control::ShareProject;
use std::path::Path;

/// The project that says it is `p`, its folder written the one way it is written here.
///
/// # Errors
/// It has no name, or no whole path.
pub(super) fn who(p: &ShareProject) -> Result<ShareProject, String> {
    if p.name.is_empty() || p.name.len() > 255 || p.name.chars().any(char::is_control) {
        return Err(format!("{:?} is not the name of a project", p.name));
    }
    let dir = Path::new(&p.dir);
    if !dir.is_absolute() {
        return Err(format!(
            "{:?} is not the whole path of a project's folder",
            p.dir
        ));
    }
    Ok(of(&p.name, &p.dir))
}

/// The project `name` in the folder `dir`, as every daemon writes it: a link to a folder is that folder, so that one project
/// is never two. One that is not there now keeps the name it was called.
pub(super) fn of(name: &str, dir: &str) -> ShareProject {
    let real = Path::new(dir).canonicalize();
    ShareProject {
        name: name.to_owned(),
        dir: real.map_or_else(|_| dir.to_owned(), |d| d.to_string_lossy().into_owned()),
    }
}

/// Whether the project's folder is gone, and not only away.
pub(super) fn gone(dir: &str) -> bool {
    let dir = Path::new(dir);
    matches!(dir.try_exists(), Ok(false)) && !away(dir, &|p| p.exists())
}

/// Whether a person let go of `p`: its folder is among `release`, and still has no doze.hcl.
pub(super) fn released(p: &ShareProject, release: &[String]) -> bool {
    release.contains(&p.dir) && doze_projects::shared::without_file(Path::new(&p.dir))
}

/// Whether `dir`, which is not there, is on a disk that is not there either: the nearest folder above it that exists is
/// one that disks are mounted in, or there is none (a drive).
fn away(dir: &Path, exists: &dyn Fn(&Path) -> bool) -> bool {
    let Some(near) = dir.ancestors().find(|p| exists(p)) else {
        return true;
    };
    let is = |p: &str| near == Path::new(p);
    let under = |p: &str| near.parent() == Some(Path::new(p));
    is("/Volumes")
        || is("/mnt")
        || is("/media")
        || under("/media")
        || is("/run/media")
        || under("/run/media")
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
