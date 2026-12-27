//! Whether Doze uses the engine of this doze home: `dzc` asks before it deletes the images and volumes, for the projects'
//! databases are among them.
//!
//! Doze uses it when it runs in this home, or when it is on this computer and the home is its own (`~/.doze`) or has
//! something of its in it. Doze is on this computer where a terminal, its installers and its packages put it, where the
//! engine's record says that it installed the engine from, or where it was when it last used the names here. A record of a
//! place where it is no more says nothing. A Doze in none of these places, that does not run, is not seen: its projects
//! are, and they are named before the question.

use super::{Run, users};
use doze_os::fs::held;
use std::path::{Path, PathBuf};

/// Where Doze is, for a person, when it uses this home. `door`: the engine's files that it carries, by the engine's record.
pub(super) fn uses(x: &Run<'_, '_>, door: Option<&Path>) -> Option<String> {
    let home = &x.io.home;
    if let Some(now) = runs(home) {
        return Some(now);
    }
    let at = door.map(Path::to_path_buf).or_else(|| installed(x))?;
    (own_home(x) || users::may_have_projects(home) || home.join("desk").exists())
        .then(|| format!("Doze ({})", at.display()))
}

/// Whether this home is the one that Doze uses when nothing says otherwise.
pub(super) fn own_home(x: &Run<'_, '_>) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let own = x.io.host.person_home();
    own.is_none_or(|own| real(&own) == real(&x.io.home))
}

/// The app or a project's daemon that runs in `home`, by the lock that each holds for as long as it does.
fn runs(home: &Path) -> Option<String> {
    let projects = std::fs::read_dir(home.join("projects"));
    let daemons = projects.into_iter().flatten().flatten();
    let locks = daemons.map(|p| p.path().join("run/doze.daemon.lock"));
    let mut locks = locks.chain([home.join("desk/app.lock")]);
    locks.find_map(|at| match held(&at) {
        Ok(false) => None,
        Ok(true) => Some("Doze, which runs now".to_owned()),
        Err(e) => Some(format!("Doze, if it runs ({}: {e})", at.display())),
    })
}

/// A doze on this computer.
fn installed(x: &Run<'_, '_>) -> Option<PathBuf> {
    let home = &x.io.home;
    let person = x.io.var("HOME").map(PathBuf::from);
    let system = |p: &str| x.io.host.system_file(p);
    let apps = [
        Some(system("/Applications")),
        person.as_ref().map(|p| p.join("Applications")),
    ];
    let app = apps.into_iter().flatten().map(|d| d.join("Doze.app"));
    let told = x.io.var("DOZE_INSTALL_DIR").map(PathBuf::from);
    let more = person.map(|p| p.join(".local/bin")).into_iter();
    // Its packages' folder, and the one in the home that an older doze used.
    let more = more.chain(told).chain([system("/usr/bin")]);
    let mut bins = doze_names::users::bins(x.io.var("PATH").as_deref(), more, home, &system);
    bins.push(home.join("bin"));
    let in_bins = |dir: &PathBuf| ["doze", "doze-app"].map(|name| dir.join(name));
    let programs = bins.iter().flat_map(in_bins).filter(|at| at.is_file());
    let used = doze_names::users::installed(home).into_iter();
    // A folder of records that does not open is not of nobody.
    let used = used.filter(|(who, at)| who == "doze" || at.ends_with(doze_names::users::USERS_DIR));
    let mut all = app.filter(|at| at.exists()).chain(programs);
    all.next().or_else(|| used.map(|(_, at)| at).next())
}
