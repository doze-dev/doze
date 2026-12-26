//! Every state a daemon's lock, its project and a state folder can be in: a person is asked only about what is proven to be
//! this home's, is not on its way up or down, and is no stack's. The daemon is a process of the test's own, which leads its
//! group as one does.

use super::tests::routes_of;
use super::{find, gather_with};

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
    /// The same, and the empty folder it is mounted on is there.
    Mount,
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
    /// What is left of it is under the name it got for its deletion, which was cut short.
    Remnant,
    Nothing,
}

/// A process of this test's own that leads its group, as a daemon does. Nothing here signals anything but its end.
struct Leader(std::process::Child);

impl Leader {
    fn new() -> Leader {
        let mut sleep = std::process::Command::new("sleep");
        sleep.arg("120");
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
    let work = match project {
        Project::Unmounted => tmp.path().join("Volumes/ext/work"),
        Project::Mount => tmp.path().join("mount/work"),
        _ => tmp.path().join("work"),
    };
    if project == Project::Mount {
        std::fs::create_dir_all(tmp.path().join("mount")).unwrap();
    }
    if matches!(project, Project::There | Project::NoFile) {
        std::fs::create_dir_all(&work).unwrap();
    }
    if project == Project::There {
        std::fs::write(work.join("doze.hcl"), "").unwrap();
    }
    let mut dir = doze_projects::StackKey::for_config(&home, &work.join("doze.hcl"))
        .dir()
        .to_path_buf();
    if kept == Kept::Remnant {
        dir = doze_projects::deleted::name_for(&dir).unwrap();
    }
    std::fs::create_dir_all(dir.join("run")).unwrap();
    let (pid, mark) = (leader.0.id(), leader.mark());
    if kept != Kept::Nothing {
        std::fs::write(dir.join("db"), "x").unwrap();
    }
    match kept {
        Kept::Data | Kept::Remnant | Kept::Nothing => {}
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
        _ => format!("{first}\nserves {}\n", work.display()),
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
#[test]
fn a_folder_and_its_daemon_in_every_state() {
    let leader = Leader::new();
    let projects = [
        Project::There,
        Project::NoFile,
        Project::Unmounted,
        Project::Mount,
        Project::Gone,
        Project::Unsaid,
    ];
    let all = [
        Kept::Data,
        Kept::Record,
        Kept::Shares,
        Kept::Running,
        Kept::Remnant,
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
                    (Lock::Free, _) if kept == Kept::Remnant => &["state"],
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

/// A link among the state folders is none, and what it leads to is not doze's.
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
