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
#[must_use]
pub fn gone(dir: &str) -> bool {
    let dir = Path::new(dir);
    matches!(dir.try_exists(), Ok(false)) && !away(dir, &|p| p.exists())
}

/// Whether a person let go of `p`: its folder is among `release`, and still has no doze.hcl.
pub(super) fn released(p: &ShareProject, release: &[String]) -> bool {
    release.contains(&p.dir) && doze_projects::shared::without_file(Path::new(&p.dir))
}

/// Where disks are mounted, and how many folders down a disk is at most: some systems have one of each person between.
const MOUNTED_IN: [(&str, usize); 4] = [
    ("/Volumes", 1),
    ("/mnt", 1),
    ("/media", 2),
    ("/run/media", 2),
];

/// Whether `dir`, which is not there, is on a disk that is not there either: what exists of its path ends above the disk,
/// or nothing of it does (a drive). The folder that disks are mounted in may be away with them: `/run/media` is, from a
/// start of the machine to the first disk.
fn away(dir: &Path, exists: &dyn Fn(&Path) -> bool) -> bool {
    let Some(near) = dir.ancestors().find(|p| exists(p)) else {
        return true;
    };
    let depth = |p: &Path| p.components().count();
    MOUNTED_IN.iter().any(|(place, down)| {
        let place = Path::new(place);
        dir.starts_with(place) && depth(near) < depth(place) + down
    })
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
