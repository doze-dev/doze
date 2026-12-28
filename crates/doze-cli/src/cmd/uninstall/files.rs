//! The doze home's own files: which can be made again and go, which are data and stay unless they are asked for, and which
//! a part that is still on the machine needs. Whose each file is `layout.rs` says; one that is not shown to be doze's stays,
//! and is named. Whether a folder somebody named as the home is doze's at all is `ours.rs`'s to say.

use super::backups::{self, Backup};
use super::{in_project, layout, ours, own_folder};
use doze_containers_cli::engine_data;
use doze_order::Order;
use doze_os::fs::{disks_in, no_disk_in, remove_whole};
use std::io;
use std::path::{Path, PathBuf};

/// What the names' set-up, the domains' routes and the certificate authority go by.
const NAMES: [&str; 14] = [
    "names.json",
    "names.json.lock",
    "names.ports.json",
    "names.ports.json.lock",
    "names-users",
    "routes.json",
    "routes.json.lock",
    "domains.json",
    "loopback.json",
    "aws-ingress.json",
    "netd.pid",
    "netd.resolver",
    "fixed.json",
    HOMES,
];
/// The other doze homes.
pub(super) const HOMES: &str = "homes";
/// The certificate authority.
const CA: &str = "ca";
/// The projects' data, and what doze keeps to look after it: it says nothing on its own.
const PROJECTS: &str = "projects";
const WITH_PROJECTS: [&str; 4] = ["shared", "resets", "held", "restores"];
/// The container engine's folder, and its data in it.
const ENGINE: &str = "containers";
const ENGINE_DATA: &str = "data";

/// Parts still on the machine, or somebody else's, whose files stay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Keep {
    pub(crate) names: bool,
    /// The authority alone: whether the machine trusts it cannot be told.
    pub(crate) ca: bool,
    pub(crate) engine: bool,
    /// The list of the other homes, for one of them uses the engine that stays.
    pub(crate) homes: bool,
}

/// What is in the home.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Files {
    /// The entries of the home, and of the engine's folder in it, with something of doze's in them that goes with doze.
    pub(crate) made: Vec<PathBuf>,
    /// Somebody's data: the projects', the engine's, and what is not shown to be doze's.
    pub(crate) projects: Option<PathBuf>,
    pub(crate) engine: Option<PathBuf>,
    pub(crate) unknown: Vec<PathBuf>,
    /// The backups, by project.
    pub(crate) backups: Vec<Backup>,
    /// The backups among what is unknown, and why each does not read.
    pub(crate) unread: Vec<(PathBuf, String)>,
    /// What has a disk mounted in it, or is on one, and where that is: all of it stays, whatever was asked for.
    pub(crate) disks: Vec<(PathBuf, PathBuf)>,
    /// Projects' own folders: all of each stays, whatever was asked for.
    pub(crate) own: Vec<PathBuf>,
    /// Goes with the projects' data.
    pub(crate) with_projects: Vec<PathBuf>,
    /// What is in the projects' folder, one by one: only these go when a yes was given for them.
    pub(crate) each_project: Vec<PathBuf>,
}

pub(super) fn names_in(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    all.order();
    all
}

pub(super) fn has_files(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut d) => d.next().is_some(),
        // One that cannot be read may have some.
        Err(e) => !matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    }
}

fn is_finders(at: &Path) -> bool {
    at.ends_with(doze_os::fs::FINDER) && at.is_file()
}

/// Whether something of the `.doze` names is in `home`.
pub(super) fn has_names(home: &Path) -> bool {
    names_in(home).iter().any(|at| is_of_names(at))
}

fn is_of_names(at: &Path) -> bool {
    let name = at.file_name().unwrap_or_default().to_string_lossy();
    name == CA || layout::is_one_of(&name, &NAMES)
}

pub(super) fn is_link(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|m| m.is_symlink())
}

impl Files {
    /// Sorts what is in `home`; what `keep` says is needed is left out of it.
    pub(crate) fn look(home: &Path, keep: Keep) -> Files {
        let mut f = Files::default();
        // The home may be a disk of its own. What cannot be told may be on one.
        let mut disks = disks_in(home).unwrap_or_else(|_| names_in(home));
        disks.retain(|d| d != home);
        for at in names_in(home) {
            let name = at.file_name().unwrap_or_default().to_string_lossy();
            let name = name.as_ref();
            if keep.names && is_of_names(&at)
                || keep.ca && name == CA
                || keep.homes && layout::is_one_of(name, &[HOMES])
            {
                continue;
            }
            match name {
                _ if disks.contains(&at) => f.disks.push((at.clone(), at)),
                ENGINE if keep.engine => {}
                ENGINE => f.engine_folder(home, &at),
                PROJECTS if has_files(&at) => f.projects_folder(home, &at),
                backups::FOLDER => f.backups_folder(home, &at),
                _ => {
                    let doze = f.sorted(home, &at);
                    if doze && WITH_PROJECTS.contains(&name) {
                        f.with_projects.push(at);
                    } else if doze {
                        f.made.push(at);
                    }
                }
            }
        }
        let of_projects = home.join(PROJECTS);
        f.keep_disks(&disks);
        f.keep_own(home);
        let kept = f.disks.iter().map(|(at, _)| at).chain(&f.own);
        if kept.into_iter().any(|at| at.starts_with(&of_projects)) {
            // It is of the ones that stay too.
            f.with_projects.clear();
        } else if f.projects.is_none() {
            f.made.append(&mut f.with_projects);
        }
        // The registry of names is a mark that this is a doze home (`ours.rs`): it goes last, so that a run which was
        // stopped here is finished by the next.
        f.made.order_by_key(|p| p.ends_with(ours::REGISTRY));
        f
    }

    /// Takes out of what may be deleted whole all that has one of `disks` in it, or is on one. What is doze's own goes file
    /// by file, and never on a disk.
    fn keep_disks(&mut self, disks: &[PathBuf]) {
        let kept = &mut self.disks;
        let mut may_go = |at: &PathBuf| {
            let on = |d: &&PathBuf| d.starts_with(at) || at.starts_with(d);
            let Some(disk) = disks.iter().find(on) else {
                return true;
            };
            let whole = if at.starts_with(disk) { disk } else { at };
            kept.push((whole.clone(), disk.clone()));
            false
        };
        self.unknown.retain(&mut may_go);
        self.unread.retain(|(at, _)| may_go(at));
        self.backups.retain(|b| may_go(&b.at));
        self.engine = self.engine.take().filter(&mut may_go);
        let had = !self.each_project.is_empty();
        self.each_project.retain(&mut may_go);
        if had && self.each_project.is_empty() {
            self.projects = None;
        }
        self.disks.order();
        self.disks.dedup();
    }

    /// Takes the projects' own folders out of what may be deleted.
    fn keep_own(&mut self, home: &Path) {
        let own = &mut self.own;
        let mut goes = |at: &PathBuf, is_own: bool| {
            own.extend(is_own.then(|| at.clone()));
            !is_own
        };
        let unread = &self.unread;
        let backup = |at: &PathBuf| unread.iter().any(|(b, _)| b == at);
        self.unknown
            .retain(|at| goes(at, !backup(at) && own_folder::is_ones(home, at)));
        let had = !self.each_project.is_empty();
        self.each_project
            .retain(|at| goes(at, own_folder::is_source(at)));
        if had && self.each_project.is_empty() {
            self.projects = None;
        }
    }

    /// Whether something at `at` is doze's; what is not is put down as such.
    fn sorted(&mut self, home: &Path, at: &Path) -> bool {
        let mut of = layout::sort(home, at);
        of.theirs.order();
        self.unknown.append(&mut of.theirs);
        !of.doze.is_empty()
    }

    fn backups_folder(&mut self, home: &Path, at: &Path) {
        self.backups = backups::look(home);
        if self.backups.is_empty() {
            if self.sorted(home, at) {
                self.made.push(at.to_path_buf());
            }
        } else {
            // Of a folder that is a link nothing is looked through here, and the backups stand for it.
            let mut of = layout::sort(home, at);
            of.theirs
                .retain(|p| p != at && !self.backups.iter().any(|b| b.at == *p));
            of.theirs.order();
            self.unknown.append(&mut of.theirs);
            // What a doze that was killed left half written is no backup.
            let half = |p: &PathBuf| p.extension().is_some_and(|x| x == "part");
            self.made.extend(of.doze.into_iter().filter(half));
        }
        let its = |p: &&PathBuf| backups::is_file_of_one(home, p);
        let unread = self.unknown.iter().filter(its);
        self.unread = unread
            .filter_map(|p| Some((p.clone(), doze_backup::shelf::unread(p)?)))
            .collect();
    }

    fn projects_folder(&mut self, home: &Path, at: &Path) {
        if is_link(at) {
            // It goes as a link, or stays: what is in it is not sorted.
            self.each_project = names_in(at);
            self.projects = Some(at.to_path_buf());
            return;
        }
        let (projects, rest): (Vec<_>, Vec<_>) = names_in(at)
            .into_iter()
            .partition(|p| layout::is_project(p));
        let rest: Vec<_> = rest.into_iter().filter(|p| !is_finders(p)).collect();
        // One that cannot be read may have some.
        if !projects.is_empty() || std::fs::read_dir(at).is_err() {
            self.projects = Some(at.to_path_buf());
        } else if rest.is_empty() && self.sorted(home, at) {
            self.made.push(at.to_path_buf());
        }
        self.unknown.extend(rest);
        // One with a project's own file stays whole, and is said by itself.
        let taken = projects.iter().filter(|p| !own_folder::is_source(p));
        let of = taken.flat_map(|p| in_project::theirs_in(p));
        self.unknown.extend(of);
        self.each_project = projects;
    }

    fn engine_folder(&mut self, home: &Path, at: &Path) {
        if is_link(at) && has_files(at) {
            // It is somewhere else: what is there is not looked through.
            self.engine = Some(at.to_path_buf());
            return;
        }
        let data = at.join(ENGINE_DATA);
        for inner in names_in(at) {
            if inner == data && has_files(&data) {
                if is_link(&data) || engine_data::is_it(&data) {
                    // What somebody else put in it goes, or stays, by its own name.
                    self.unknown.extend(engine_data::not_its(&data));
                    self.engine = Some(inner);
                } else {
                    self.unknown.push(inner);
                }
            } else if self.sorted(home, &inner) {
                self.made.push(inner);
            }
        }
        if names_in(at).is_empty() && self.sorted(home, at) {
            self.made.push(at.to_path_buf());
        }
    }

    /// Whether none of it is somebody's data.
    pub(crate) fn no_data(&self) -> bool {
        self.projects.is_none()
            && self.engine.is_none()
            && self.unknown.is_empty()
            && self.backups.is_empty()
            && self.disks.is_empty()
            && self.own.is_empty()
    }

    /// Where data is that the home only leads to: each link among the data, or just inside it, and the folder outside the
    /// home that it leads to. A link goes as a link, so what is there stays.
    pub(crate) fn elsewhere(&self, home: &Path) -> Vec<(PathBuf, PathBuf)> {
        let home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        let top = self.projects.iter().chain(&self.engine);
        let mut at: Vec<PathBuf> = top.chain(&self.unknown).cloned().collect();
        // A backup's path is `backups/<stack>/<name>`.
        let shelf = self.backups.first().and_then(|b| b.at.ancestors().nth(2));
        at.extend(shelf.map(Path::to_path_buf));
        let real = |p: &PathBuf| p.is_dir() && !is_link(p);
        // A project's own folder, and one database's in it.
        for deep in [&["clusters"][..], &[]] {
            let all = self.each_project.iter().chain(&self.unknown);
            for project in all.filter(|p| real(p)) {
                let inside = deep.iter().fold(project.clone(), |p, d| p.join(d));
                at.extend(names_in(&inside));
            }
        }
        at.extend(self.each_project.iter().cloned());
        at.extend(
            self.engine
                .iter()
                .filter(|p| real(p))
                .flat_map(|p| names_in(p)),
        );
        let mut out: Vec<(PathBuf, PathBuf)> = at
            .into_iter()
            .filter(|p| is_link(p))
            .filter_map(|p| Some((std::fs::canonicalize(&p).ok()?, p)))
            .filter(|(to, _)| !to.starts_with(&home))
            .map(|(to, p)| (p, to))
            .collect();
        out.order();
        out.dedup_by(|a, b| a.0 == b.0);
        // Through a `projects` that is a link itself, one is enough to say where all of it is.
        let links: Vec<PathBuf> = out.iter().map(|(p, _)| p.clone()).collect();
        out.retain(|(p, _)| !links.iter().any(|l| l != p && p.starts_with(l)));
        out
    }
}

/// Removes what is doze's of each of `made`, the entries of the home `home`; the ones that could not be, and why.
pub(crate) fn remove_made(home: &Path, made: &[PathBuf]) -> Vec<(PathBuf, io::Error)> {
    made.iter()
        .flat_map(|at| layout::remove(home, at).left)
        .collect()
}

/// Removes each of `paths` whole, a link as a link; the ones that could not be, and why: a disk may be mounted in one. A path
/// that is gone is gone.
pub(crate) fn remove<'a>(
    paths: impl IntoIterator<Item = &'a PathBuf>,
) -> Vec<(PathBuf, io::Error)> {
    paths
        .into_iter()
        .filter_map(|p| match remove_whole(p) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Some((p.clone(), e)),
            _ => None,
        })
        .collect()
}

/// What came of removing the projects' folders.
#[derive(Debug, Default)]
pub(crate) struct Removed {
    /// A daemon runs for these now.
    pub(crate) in_use: Vec<PathBuf>,
    /// These were not there when the yes was given.
    pub(crate) new: Vec<PathBuf>,
    pub(crate) left: Vec<(PathBuf, io::Error)>,
}

impl Removed {
    pub(crate) fn all(&self) -> bool {
        self.in_use.is_empty() && self.new.is_empty() && self.left.is_empty()
    }
}

/// Removes the projects' folder `at`, or the link that stands for it: each of `agreed` while its daemon's lock is held, so
/// none that runs loses its files. One that is no longer or not among them stays, and so does what is no project's. What in one
/// is not doze's goes only when it is one of `theirs`.
pub(crate) fn remove_projects(at: &Path, agreed: &[PathBuf], theirs: &[PathBuf]) -> Removed {
    let mut r = Removed::default();
    if is_link(at) {
        r.left = remove([&at.to_path_buf()]);
        return r;
    }
    if let Err(e) = std::fs::read_dir(at) {
        r.left.push((at.to_path_buf(), e));
        return r;
    }
    for p in names_in(at) {
        if is_finders(&p) {
            r.left.extend(remove([&p]));
        } else if !agreed.contains(&p) {
            // One with a disk in it is said by itself, and so is one with a project's own file.
            let said = no_disk_in(&p).is_err() || own_folder::is_source(&p);
            if layout::is_project(&p) && !said {
                r.new.push(p);
            }
        } else if is_link(&p) || !p.is_dir() {
            r.left.extend(remove([&p]));
        } else {
            remove_project(at, p, theirs, &mut r);
        }
    }
    if names_in(at).is_empty()
        && let Err(e) = std::fs::remove_dir(at)
    {
        r.left.push((at.to_path_buf(), e));
    }
    r
}

/// One project's folder: out of its place first, with its lock held, so that a daemon which starts now begins with nothing
/// and never has files taken from under it.
fn remove_project(projects: &Path, dir: PathBuf, theirs: &[PathBuf], r: &mut Removed) {
    // A disk goes with its folder when that is renamed.
    let ready = no_disk_in(&dir).and_then(|()| std::fs::create_dir_all(dir.join("run")));
    if let Err(e) = ready {
        r.left.push((dir, e));
        return;
    }
    let held = match doze_daemon::hold(&dir) {
        Ok(held) => held,
        Err(_) if held_by_another(&dir) => return r.in_use.push(dir),
        Err(why) => return r.left.push((dir, io::Error::other(why))),
    };
    // Windows moves no folder with an open file in it.
    let held = cfg!(unix).then_some(held);
    let mut stays = in_project::theirs_in(&dir);
    stays.retain(|p| !theirs.contains(p));
    if !stays.is_empty() {
        // They keep the folder they are in, by its name.
        r.left.extend(in_project::take_apart(&dir, &stays));
        return;
    }
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    let going = projects.join(format!("{}{name}", ours::GOING));
    let from = match doze_os::fs::rename_folder(&dir, &going) {
        Ok(()) => going,
        Err(_) => dir,
    };
    r.left.extend(in_project::take_apart(&from, &[]));
    drop(held);
}

fn held_by_another(dir: &Path) -> bool {
    doze_daemon::lock_holder(dir) != doze_daemon::LockHolder::Nobody
}

/// Removes the folders that are left empty: the engine's, then the home itself. A home that is a link goes as a link once
/// nothing is in the folder it leads to, which stays.
pub(crate) fn remove_empty(home: &Path) {
    let _ = std::fs::remove_dir(home.join(ENGINE));
    if !is_link(home) {
        let _ = std::fs::remove_dir(home);
    } else if names_in(home).is_empty() {
        let _ = std::fs::remove_file(home);
    }
}

/// What `path` takes on the disk, links not followed. A database file's holes and an engine's sparse disk count for what
/// they take, not for their length.
pub(crate) fn size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    let mut total = on_disk(&meta);
    let mut dirs = if meta.is_dir() {
        vec![path.to_path_buf()]
    } else {
        Vec::new()
    };
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if let Ok(m) = e.metadata() {
                total = total.saturating_add(on_disk(&m));
                if m.is_dir() {
                    dirs.push(e.path());
                }
            }
        }
    }
    total
}

#[cfg(unix)]
fn on_disk(m: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    m.blocks().saturating_mul(512)
}

#[cfg(not(unix))]
fn on_disk(m: &std::fs::Metadata) -> u64 {
    m.len()
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
