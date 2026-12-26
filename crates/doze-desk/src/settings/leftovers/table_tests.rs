//! Every state a daemon, a state folder and a route can be in: a person is asked only about what is proven to be this
//! home's, is not on its way up or down, and is no stack's.
//!
//! Every state a route can be in, against doze-names' verdict: Settings › Left behind offers
//! exactly what doze-names calls doze's and unneeded, and doctor and `doze trust` (one request, doctor's) read the
//! same. A temporary home and a resolver folder of its own; nothing touches the machine.
//! doze's authority is in every one of them, and no state offers it for removal.

use std::path::{Path, PathBuf};

use doze_doctor::domains::{Source, StackDomains, request_with};

use super::tests::{ours, routes_of};
use super::{Leftover, find, found_twice, gather_with, summary};

/// What the daemon's lock in a state folder says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lock {
    /// Nobody holds it.
    Free,
    /// Held by the process it names, with its mark.
    Proven,
    /// Held, and the process with the number is another one.
    AnotherMark,
    /// Held by one that has said nothing yet, or never does (an older doze).
    Silent,
}

/// The project that the daemon serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Project {
    There,
    /// Its folder is there without a doze.hcl: it is on another git branch.
    NoFile,
    /// On a disk that is not there now.
    Unmounted,
    Gone,
    /// The lock does not say.
    Unsaid,
}

/// What else is in the state folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Data,
    /// The project's record as well: Home lists it.
    Record,
    /// The record of what projects share.
    Shares,
    /// The record of a process that runs still.
    Running,
    Nothing,
}

/// A process of this test's own that leads its group, as a daemon does. Nothing here signals anything but its end.
struct Leader(std::process::Child);

impl Leader {
    fn new() -> Leader {
        let mut sleep = std::process::Command::new("sleep");
        sleep.arg("120");
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut sleep, 0);
        Leader(sleep.spawn().unwrap())
    }

    fn mark(&self) -> String {
        doze_os::identity::mark(self.0.id()).unwrap()
    }
}

impl Drop for Leader {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What the list says of a folder that is so.
fn offered(leader: &Leader, lock: Lock, project: Project, kept: Kept) -> Vec<&'static str> {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let dir = home.join("projects/work-1");
    std::fs::create_dir_all(dir.join("run")).unwrap();
    let work = match project {
        Project::Unmounted => tmp.path().join("Volumes/ext/work"),
        _ => tmp.path().join("work"),
    };
    if matches!(project, Project::There | Project::NoFile) {
        std::fs::create_dir_all(&work).unwrap();
    }
    if project == Project::There {
        std::fs::write(work.join("doze.hcl"), "").unwrap();
    }
    let (pid, mark) = (leader.0.id(), leader.mark());
    if kept != Kept::Nothing {
        std::fs::write(dir.join("db"), "x").unwrap();
    }
    match kept {
        Kept::Data | Kept::Nothing => {}
        Kept::Record => std::fs::write(dir.join("project.json"), "{}").unwrap(),
        Kept::Shares => std::fs::write(dir.join("shares.json"), "{}").unwrap(),
        Kept::Running => {
            let record = format!("{pid}\n1\nterm 100\nmark {mark}\n");
            std::fs::write(dir.join("run/backend-db.pid"), record).unwrap();
        }
    }
    let first = match lock {
        Lock::Free | Lock::Proven => format!("{pid} {mark}"),
        Lock::AnotherMark => format!("{pid} 1.0"),
        Lock::Silent => String::new(),
    };
    let said = match project {
        Project::Unsaid => first,
        _ => format!("{first}\nserves {}", work.display()),
    };
    // An empty folder has not even a lock.
    let mut file = None;
    if !(kept == Kept::Nothing && lock == Lock::Free) {
        let path = dir.join("run/doze.daemon.lock");
        std::fs::write(&path, said).unwrap();
        file = Some(std::fs::File::options().append(true).open(path).unwrap());
    }
    if lock != Lock::Free {
        file.as_ref().unwrap().try_lock().unwrap();
    }
    let routes = routes_of(&home, &tmp.path().join("resolver"));
    find(&gather_with(&routes)).iter().map(|l| l.kind).collect()
}

/// A daemon is offered only when it is proven to run in this home's own folder and its project was deleted; data only when
/// nothing runs there and its project was deleted or nothing says which it is.
#[cfg(unix)]
#[test]
fn a_folder_and_its_daemon_in_every_state() {
    let leader = Leader::new();
    let projects = [
        Project::There,
        Project::NoFile,
        Project::Unmounted,
        Project::Gone,
        Project::Unsaid,
    ];
    let all = [
        Kept::Data,
        Kept::Record,
        Kept::Shares,
        Kept::Running,
        Kept::Nothing,
    ];
    for lock in [Lock::Free, Lock::Proven, Lock::AnotherMark, Lock::Silent] {
        for project in projects {
            for kept in all {
                let somebodys = matches!(kept, Kept::Record | Kept::Shares);
                let want: &[&str] = match (lock, project) {
                    _ if somebodys => &[],
                    (Lock::Proven, Project::Gone) => &["daemon"],
                    (Lock::Free, Project::Gone | Project::Unsaid) if kept == Kept::Data => {
                        &["state"]
                    }
                    _ => &[],
                };
                assert_eq!(
                    offered(&leader, lock, project, kept),
                    want,
                    "{lock:?}, {project:?}, {kept:?}"
                );
            }
        }
    }
}

/// "Clean up 2" offered to stop doze's own daemon for shared containers, whose doze.hcl is never there, and the daemon of
/// somebody's test in another home, whose doze.hcl was. Neither is left behind.
#[test]
fn the_shared_daemon_and_another_homes_make_an_empty_list() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("you/.doze");
    let theirs = tmp.path().join("try/home");
    let mut held = Vec::new();
    for (home, slug, project) in [
        (
            &home,
            doze_projects::shared::key(&home).slug(),
            home.join("shared"),
        ),
        (&theirs, "stack-1".to_owned(), tmp.path().join("gone")),
    ] {
        let run = home.join("projects").join(slug).join("run");
        std::fs::create_dir_all(&run).unwrap();
        let path = run.join("doze.daemon.lock");
        std::fs::write(&path, format!("201 1.0\nserves {}", project.display())).unwrap();
        let lock = std::fs::File::options().append(true).open(path).unwrap();
        lock.try_lock().unwrap();
        held.push(lock);
    }
    let m = gather_with(&routes_of(&home, &tmp.path().join("resolver")));
    assert_eq!(m.dirs.len(), 1, "another home's folder is not looked at");
    let items = find(&m);
    assert_eq!(items, []);
    assert!(summary(&items).starts_with("nothing: "));
}

/// A link among the state folders is none, and what it leads to is not doze's.
#[cfg(unix)]
#[test]
fn a_link_is_no_state_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, work) = (tmp.path().join("home"), tmp.path().join("work"));
    std::fs::create_dir_all(home.join("projects")).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("notes"), "x").unwrap();
    std::os::unix::fs::symlink(&work, home.join("projects/work-1")).unwrap();
    let m = gather_with(&routes_of(&home, &tmp.path().join("resolver")));
    assert_eq!((m.dirs.len(), find(&m)), (0, Vec::new()));
}

/// One look is no proof: what starts or stops is out of step for a moment.
#[test]
fn nothing_is_left_behind_by_one_look() {
    let of = |id: &str| Leftover {
        id: id.to_owned(),
        ..Leftover::default()
    };
    let (a, b, reused) = (of("pid:7:1.0"), of("dir:/x"), of("pid:7:2.0"));
    let both = [a.clone(), b];
    assert_eq!(found_twice(&[], &both), [], "the first look");
    let one = std::slice::from_ref(&a);
    assert_eq!(found_twice(one, &both), one);
    assert_eq!(found_twice(&both, &[]), [], "it is gone");
    assert_eq!(found_twice(one, &[reused]), [], "another process");
}

const DOMAIN: &str = "dev.acme.test";

/// The project folder that recorded the route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Folder {
    DozeHcl,
    /// Started with `-c other.hcl`.
    OtherHcl,
    /// There, and cannot be read now.
    Unreadable,
    /// On a disk that is not mounted: the folder and its parent are missing.
    Unmounted,
    /// Deleted: its parent is there, it is not.
    Gone,
}

/// The domain's resolver file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum File {
    /// doze's, to this zone's resolver.
    Ours,
    /// doze's text, to another port (another home's resolver, an older doze): not this zone's route.
    OtherPort,
    /// Someone else's (a dnsmasq on port 53).
    Foreign,
}

impl Folder {
    fn claims(self) -> bool {
        self != Folder::Gone
    }

    /// Makes the folder under `root`, as this state has it; its path.
    fn make(self, root: &Path) -> PathBuf {
        let dir = match self {
            Folder::Unmounted => root.join("Volumes/ext/acme"),
            _ => root.join("work/acme"),
        };
        std::fs::create_dir_all(root.join("work")).unwrap();
        match self {
            Folder::DozeHcl | Folder::Unreadable => {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("doze.hcl"), "").unwrap();
            }
            Folder::OtherHcl => {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("other.hcl"), "").unwrap();
            }
            Folder::Unmounted | Folder::Gone => {}
        }
        if self == Folder::Unreadable {
            lock(&dir, true);
        }
        dir
    }
}

/// Takes a folder's permissions away (or gives them back, so the temporary folder can go).
#[cfg(unix)]
fn lock(dir: &Path, locked: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if locked { 0o000 } else { 0o755 };
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn lock(_: &Path, _: bool) {}

impl File {
    fn text(self) -> String {
        match self {
            File::Ours => ours(),
            File::OtherPort => "nameserver 127.0.0.1\nport 59999\n".into(),
            File::Foreign => "nameserver 127.0.0.1\n".into(),
        }
    }
}

/// One row: what doze-names says, what Left behind offers, what doctor and `doze trust` would do.
fn row(folder: Folder, file: File) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let resolver = tmp.path().join("resolver");
    std::fs::create_dir_all(home.join("ca")).unwrap();
    std::fs::create_dir_all(&resolver).unwrap();
    std::fs::write(home.join("ca/root.crt"), "x").unwrap();
    let dir = folder.make(tmp.path());
    let rec = serde_json::json!({ DOMAIN: [dir.to_string_lossy()] });
    std::fs::write(home.join("routes.json"), rec.to_string()).unwrap();
    std::fs::write(resolver.join(DOMAIN), file.text()).unwrap();
    let routes = routes_of(&home, &resolver);
    let case = format!("{folder:?}, {file:?}");

    // doze-names' verdict, as the table says it should be.
    let verdict = doze_names::leftovers::of(&routes);
    let stale = !folder.claims() && file == File::Ours;
    assert_eq!(verdict.routes.contains(&DOMAIN.to_owned()), stale, "{case}");
    assert_eq!(verdict.routes.len(), usize::from(stale), "{case}");

    // Left behind offers exactly that.
    let items = find(&gather_with(&routes));
    let offered: Vec<String> = items
        .iter()
        .filter_map(|l| l.id.strip_prefix("route:").map(str::to_owned))
        .collect();
    assert_eq!(offered, verdict.routes, "{case}");
    // doze's authority is never offered, in any state (owner, 2026-12-13).
    assert!(!items.iter().any(|l| l.id == "ca:"), "{case}");

    // Doctor's and `doze trust`'s request prunes the same routes, and keeps every route a project may still mean.
    let none = StackDomains {
        dir: String::new(),
        domains: Vec::new(),
        source: Source::Recorded,
    };
    let req = request_with(&routes, &none, None);
    assert_eq!(req.prune, verdict.routes, "{case}");
    let keep = routes.keep(&[], &req.prune);
    assert_eq!(keep.contains(&DOMAIN.to_owned()), folder.claims(), "{case}");
    // Doctor never says the authority is left behind either.
    let said = doze_doctor::leftovers::checks_with(&routes)
        .iter()
        .any(|c| c.name == "leftovers: certificate authority");
    assert!(!said, "{case}");

    if folder == Folder::Unreadable {
        lock(&dir, false);
    }
}

#[test]
fn left_behind_offers_what_doze_names_says_and_doctor_and_trust_agree() {
    let mut folders = vec![
        Folder::DozeHcl,
        Folder::OtherHcl,
        Folder::Unmounted,
        Folder::Gone,
    ];
    // An unreadable folder needs permissions to take away, and a reader they bind (root reads anything).
    if cfg!(unix) && doze_os::process::uid() != 0 {
        folders.push(Folder::Unreadable);
    }
    for folder in folders {
        for file in [File::Ours, File::OtherPort, File::Foreign] {
            row(folder, file);
        }
    }
}
